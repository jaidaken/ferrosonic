//! An on/off setting.

use serde::{Deserialize, Serialize};

/// An on/off setting. Stored as `true` or `false`, in the config file and on the socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "bool", into = "bool")]
pub enum Switch {
    /// The feature is off.
    #[default]
    Off,
    /// The feature is on.
    On,
}

impl Switch {
    /// Whether the setting is on.
    ///
    /// ```
    /// use ferrosonic::config::Switch;
    /// assert!(Switch::On.is_on());
    /// assert!(!(!Switch::On).is_on());
    /// ```
    #[must_use]
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }
}

impl From<bool> for Switch {
    fn from(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }
}

impl From<Switch> for bool {
    fn from(switch: Switch) -> Self {
        switch.is_on()
    }
}

impl std::ops::Not for Switch {
    type Output = Self;

    fn not(self) -> Self {
        Self::from(!self.is_on())
    }
}
