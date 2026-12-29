//! Read-only view of the user's own cava config (`~/.config/cava/config`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use tracing::warn;

/// Sample rate ferrosonic asks for while the user has not picked an input method.
const DEFAULT_SAMPLE_RATE: u32 = 96000;
/// Lowest rate cava falls back to for an input method the user picked.
const CAVA_SAMPLE_RATE: u32 = 44100;

/// The user's cava config: the raw text plus its `section:key` values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CavaUserConfig {
    text: String,
    values: BTreeMap<String, String>,
}

impl CavaUserConfig {
    /// Where cava keeps its config: `$XDG_CONFIG_HOME`, else `~/.config`, on every platform.
    fn path() -> Option<PathBuf> {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
            .map(|dir| dir.join("cava").join("config"))
    }

    /// Read the config; empty when the user has none.
    #[must_use]
    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        match std::fs::read(&path) {
            Ok(bytes) => Self::parse(&String::from_utf8_lossy(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => {
                warn!("Cannot read {}: {e}; using the defaults", path.display());
                Self::default()
            }
        }
    }

    /// Parse INI text the way cava does: keys ignore case and the last value wins.
    ///
    /// ```
    /// use ferrosonic::cava_user::CavaUserConfig;
    /// let c = CavaUserConfig::parse("[general]\nBars = 4 ; few\nbars = 9\n");
    /// assert_eq!(c.get("general:bars"), Some("9"));
    /// ```
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut section = String::new();
        let mut values = BTreeMap::new();
        for line in text.lines().map(str::trim) {
            if line.starts_with(['#', ';']) {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.split(']').next()) {
                section = name.trim().to_ascii_lowercase();
            } else if let Some((key, raw)) = line.split_once('=') {
                let key = key.trim().to_ascii_lowercase();
                values.insert(format!("{section}:{key}"), unquote(raw.trim()).to_string());
            }
        }
        Self {
            text: text.to_string(),
            values,
        }
    }

    /// The file as written.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// True when there is no file, or it sets nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// The value of a `section:key`, or `None` when unset.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    /// Whether the file sets any colour or a cava theme.
    #[must_use]
    pub fn has_colors(&self) -> bool {
        self.values.keys().any(|k| k.starts_with("color:"))
    }

    /// True while the file leaves the input method to cava.
    #[must_use]
    pub fn default_input(&self) -> bool {
        self.get("input:method").is_none()
    }

    /// The sample rate cava will capture at.
    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.get("input:sample_rate")
            .and_then(leading_number)
            .unwrap_or_else(|| {
                if self.default_input() {
                    DEFAULT_SAMPLE_RATE
                } else {
                    CAVA_SAMPLE_RATE
                }
            })
    }
}

/// The number at the start of `raw`: cava reads `48000hz` as 48000.
pub(crate) fn leading_number(raw: &str) -> Option<u32> {
    let digits = raw.split(|c: char| !c.is_ascii_digit()).next()?;
    digits.parse().ok()
}

fn unquote(raw: &str) -> &str {
    for q in ['"', '\''] {
        if let Some(rest) = raw.strip_prefix(q) {
            return rest.split(q).next().unwrap_or(rest);
        }
    }
    raw.split([';', '#']).next().unwrap_or(raw).trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_reads_quotes_comments_and_case_like_cava() {
        let c = CavaUserConfig::parse(
            "; bars = 1\n[Color]\nTheme = 'my#theme' ; x\nforeground = \"#ff0000\"\n[output]\nchannels = mono # y\n",
        );
        assert_eq!(c.get("color:theme"), Some("my#theme"));
        assert_eq!(c.get("color:foreground"), Some("#ff0000"));
        assert_eq!(c.get("output:channels"), Some("mono"));
        assert_eq!(c.get("general:bars"), None);
        assert!(c.has_colors());
    }

    #[test]
    fn a_fully_commented_file_changes_nothing() {
        let c = CavaUserConfig::parse("[general]\n; framerate = 30\n[color]\n; theme = 'x'\n");
        assert!(!c.has_colors());
        assert_eq!(c.get("general:framerate"), None);
        assert_eq!(c.sample_rate(), 96000);
    }

    #[test]
    fn a_chosen_input_method_uses_the_cava_sample_rate() {
        let c = CavaUserConfig::parse("[input]\nmethod = fifo\n");
        assert_eq!(c.sample_rate(), 44100);
        let c = CavaUserConfig::parse("[input]\nmethod = fifo\nsample_rate = 48000\n");
        assert_eq!(c.sample_rate(), 48000);
        let c = CavaUserConfig::parse("[input]\nsample_rate = 44100hz\n");
        assert_eq!(c.sample_rate(), 44100, "cava ignores the suffix too");
    }
}
