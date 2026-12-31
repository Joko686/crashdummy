//! Running the command with other environment variables.

mod locale;
mod stripped;
mod timezone;
mod variants;

use crate::scenario::Scenario;

pub(super) const SCENARIOS: &[&dyn Scenario] =
    &[&locale::Locale, &timezone::Timezone, &stripped::NoHome, &stripped::MinEnv];
