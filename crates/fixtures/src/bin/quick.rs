//! Known good: finishes within a few milliseconds, usually before anyone can kill it.

fn main() -> std::io::Result<()> {
    let temporary = std::env::temp_dir().join(format!("quick-{}.tmp", std::process::id()));
    std::fs::write(&temporary, "result\n")?;
    std::fs::rename(&temporary, "out.txt")
}
