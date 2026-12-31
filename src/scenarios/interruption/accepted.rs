//! Which final files count as right after a disturbance.

use std::cell::OnceCell;
use std::collections::BTreeSet;

use crate::context::{Context, Judgement};
use crate::crash;
use crate::error::Result;
use crate::runner::{Exit, Finished};
use crate::sandbox::Sandbox;
use crate::tree::{Diff, Tree};

/// Judges like [`Context::judge`], but also accepts files as they are after two clean
/// runs in a row: some tools append on every run, and a disturbed run may count or not.
/// That second reference is made at most once, and only when it is needed.
#[derive(Default)]
pub struct Accepted {
    /// `None` inside if two clean runs in a row do not work.
    twice: OnceCell<Option<(Sandbox, Tree)>>,
}

impl Accepted {
    pub fn judge(&self, ctx: &Context, sandbox: &Sandbox, run: &Finished) -> Result<Judgement> {
        let mut judgement = ctx.judge(sandbox, run)?;
        if !judgement.diff.is_empty()
            && let Some((reference, want)) = self.twice(ctx)?
        {
            let other = ctx.tree(sandbox)?.diff(sandbox, want, reference, &ctx.baseline.volatile);
            keep_common(&mut judgement.diff, &other);
        }
        Ok(judgement)
    }

    fn twice(&self, ctx: &Context) -> Result<Option<&(Sandbox, Tree)>> {
        if self.twice.get().is_none() {
            let _ = self.twice.set(two_runs(ctx)?);
        }
        Ok(self.twice.get().and_then(Option::as_ref))
    }

    pub fn discard(&self, ctx: &Context) {
        if let Some(Some((sandbox, _))) = self.twice.get() {
            ctx.discard(sandbox);
        }
    }
}

fn two_runs(ctx: &Context) -> Result<Option<(Sandbox, Tree)>> {
    let sandbox = ctx.sandbox()?;
    let spec = ctx.spec(&sandbox)?;
    for _ in 0..2 {
        let run = ctx.run(&spec)?;
        if run.exit != Exit::Code(ctx.baseline.exit_code) || crash::signature(&run).is_some() {
            ctx.discard(&sandbox);
            return Ok(None);
        }
    }
    let tree = ctx.tree(&sandbox)?;
    Ok(Some((sandbox, tree)))
}

/// Leaves only the paths in `diff` that `other` complains about as well.
fn keep_common(diff: &mut Diff, other: &Diff) {
    let wrong: BTreeSet<&str> = other
        .missing
        .iter()
        .chain(&other.extra)
        .chain(other.changed.iter().map(|(path, _)| path))
        .map(String::as_str)
        .collect();
    diff.missing.retain(|path| wrong.contains(path.as_str()));
    diff.extra.retain(|path| wrong.contains(path.as_str()));
    diff.changed.retain(|(path, _)| wrong.contains(path.as_str()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Change;

    #[test]
    fn a_path_is_wrong_only_if_both_references_disagree() {
        let changed = |path: &str| (path.to_owned(), Change::Content { have: 1, want: 2 });
        let mut diff = Diff {
            missing: vec!["gone".into()],
            extra: vec!["lock".into(), "second".into()],
            changed: vec![changed("log"), changed("out")],
        };
        let other =
            Diff { missing: vec!["gone".into()], extra: vec!["lock".into()], changed: vec![changed("out")] };
        keep_common(&mut diff, &other);
        assert_eq!(diff, other);
    }
}
