//! One key plus modifiers: parsing key strings and showing them in hints.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// A key plus modifiers, normalised so a parsed string equals the matching terminal event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeySpec {
    code: KeyCode,
    mods: KeyModifiers,
}

impl KeySpec {
    // Terminals report a typed capital as its own char, sometimes with SHIFT as well; Ctrl+letter arrives in either case.
    pub(crate) fn new(code: KeyCode, mods: KeyModifiers) -> Self {
        let mut mods = mods;
        let code = match code {
            KeyCode::Char(c) => {
                mods.remove(KeyModifiers::SHIFT);
                if mods.contains(KeyModifiers::CONTROL) {
                    KeyCode::Char(c.to_ascii_lowercase())
                } else {
                    KeyCode::Char(c)
                }
            }
            KeyCode::BackTab => {
                mods.insert(KeyModifiers::SHIFT);
                KeyCode::BackTab
            }
            other => other,
        };
        Self { code, mods }
    }

    /// The spec a terminal key event matches.
    #[must_use]
    pub fn from_event(ev: &KeyEvent) -> Self {
        Self::new(ev.code, ev.modifiers)
    }

    /// Parse a key string such as `l`, `T`, `ctrl+r`, `shift+j`, `pageup`, `f5` or `space`.
    ///
    /// ```
    /// use ferrosonic::app::keys::KeySpec;
    /// assert_eq!(KeySpec::parse("shift+t"), KeySpec::parse("T"));
    /// assert!(KeySpec::parse("ctrl+").is_err());
    /// ```
    ///
    /// # Errors
    /// Returns a message naming the part that is not a key.
    pub fn parse(s: &str) -> Result<Self, String> {
        let s = s.trim();
        if s.is_empty() {
            return Err("empty key".to_string());
        }
        let (mod_part, key_part) = if s == "+" {
            ("", "+")
        } else if let Some(head) = s.strip_suffix("++") {
            (head, "+")
        } else {
            s.rsplit_once('+').unwrap_or(("", s))
        };
        let mut mods = KeyModifiers::NONE;
        if !mod_part.is_empty() {
            for token in mod_part.split('+') {
                mods |= match token.trim().to_ascii_lowercase().as_str() {
                    "ctrl" | "control" => KeyModifiers::CONTROL,
                    "alt" => KeyModifiers::ALT,
                    "shift" => KeyModifiers::SHIFT,
                    other => return Err(format!("unknown modifier \"{other}\"")),
                };
            }
        }
        let key_part = key_part.trim();
        let mut code = parse_key_name(key_part)?;
        if mods.contains(KeyModifiers::SHIFT) {
            match code {
                KeyCode::Char(c) if c.is_alphabetic() => {
                    code = KeyCode::Char(c.to_uppercase().next().unwrap_or(c));
                }
                KeyCode::Char(_) => {
                    return Err("shift combines only with letters and named keys".to_string());
                }
                KeyCode::Tab => code = KeyCode::BackTab,
                _ => {}
            }
        }
        Ok(Self::new(code, mods))
    }

    /// Short text for hints, for example `Ctrl+R`, `PgUp`, `→`.
    #[must_use]
    pub fn display(&self) -> String {
        let mut out = String::new();
        if self.mods.contains(KeyModifiers::CONTROL) {
            out.push_str("Ctrl+");
        }
        if self.mods.contains(KeyModifiers::ALT) {
            out.push_str("Alt+");
        }
        if self.mods.contains(KeyModifiers::SHIFT) {
            out.push_str("Shift+");
        }
        match self.code {
            KeyCode::Char(' ') => out.push_str("Space"),
            KeyCode::Char(c) if self.mods.contains(KeyModifiers::CONTROL) => {
                out.push(c.to_ascii_uppercase());
            }
            KeyCode::Char(c) => out.push(c),
            KeyCode::Enter => out.push_str("Enter"),
            KeyCode::Esc => out.push_str("Esc"),
            KeyCode::Tab | KeyCode::BackTab => out.push_str("Tab"),
            KeyCode::Backspace => out.push_str("Backspace"),
            KeyCode::Delete => out.push_str("Del"),
            KeyCode::Insert => out.push_str("Ins"),
            KeyCode::Home => out.push_str("Home"),
            KeyCode::End => out.push_str("End"),
            KeyCode::PageUp => out.push_str("PgUp"),
            KeyCode::PageDown => out.push_str("PgDn"),
            KeyCode::Up => out.push('↑'),
            KeyCode::Down => out.push('↓'),
            KeyCode::Left => out.push('←'),
            KeyCode::Right => out.push('→'),
            KeyCode::F(n) => {
                out.push('F');
                out.push_str(&n.to_string());
            }
            _ => out.push('?'),
        }
        out
    }
}

fn parse_key_name(name: &str) -> Result<KeyCode, String> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Ok(match c {
            '↑' => KeyCode::Up,
            '↓' => KeyCode::Down,
            '←' => KeyCode::Left,
            '→' => KeyCode::Right,
            other => KeyCode::Char(other),
        });
    }
    let lower = name.to_ascii_lowercase();
    let code = match lower.as_str() {
        "enter" | "return" => KeyCode::Enter,
        "esc" | "escape" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        "backtab" => KeyCode::BackTab,
        "space" => KeyCode::Char(' '),
        "backspace" => KeyCode::Backspace,
        "delete" | "del" => KeyCode::Delete,
        "insert" | "ins" => KeyCode::Insert,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" | "pgup" => KeyCode::PageUp,
        "pagedown" | "pgdn" | "pgdown" => KeyCode::PageDown,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        other => {
            let n = other
                .strip_prefix('f')
                .and_then(|n| n.parse::<u8>().ok())
                .filter(|n| (1..=24).contains(n));
            match n {
                Some(n) => KeyCode::F(n),
                None => return Err(format!("unknown key name \"{name}\"")),
            }
        }
    };
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Option<KeySpec> {
        KeySpec::parse(s).ok()
    }

    #[test]
    fn parse_forms() {
        assert_eq!(
            p("l"),
            Some(KeySpec::new(KeyCode::Char('l'), KeyModifiers::NONE))
        );
        assert_eq!(p("T"), p("shift+t"));
        assert_eq!(p("Ctrl+R"), p("ctrl+r"));
        assert_eq!(
            p("ctrl++"),
            Some(KeySpec::new(KeyCode::Char('+'), KeyModifiers::CONTROL))
        );
        assert_eq!(
            p("+"),
            Some(KeySpec::new(KeyCode::Char('+'), KeyModifiers::NONE))
        );
        assert_eq!(p("PgUp"), p("pageup"));
        assert_eq!(
            p("F12"),
            Some(KeySpec::new(KeyCode::F(12), KeyModifiers::NONE))
        );
        assert_eq!(p("shift+tab"), p("backtab"));
        assert_eq!(
            p("space"),
            Some(KeySpec::new(KeyCode::Char(' '), KeyModifiers::NONE))
        );
        assert!(p("shift+tab").is_some());
    }

    #[test]
    fn parse_rejects_bad_keys() {
        for bad in [
            "", "ctrl+", "hyper+x", "f25", "f0", "shift+1", "nonsense", "a+b+c",
        ] {
            assert!(KeySpec::parse(bad).is_err(), "{bad:?} parsed");
        }
    }

    #[test]
    fn display_round_trips_through_parse() {
        for k in [
            "q",
            "1",
            "f1",
            "space",
            "-",
            "+",
            "=",
            "[",
            "]",
            "shift+t",
            "ctrl+r",
            "up",
            "down",
            "left",
            "right",
            "enter",
            "esc",
            "tab",
            "backspace",
            "pageup",
            "pagedown",
            "home",
            "end",
            "shift+j",
            "/",
            "alt+x",
            "shift+tab",
            "delete",
        ] {
            let spec = p(k);
            assert!(spec.is_some(), "{k} parses");
            assert_eq!(
                spec.and_then(|s| p(&s.display())),
                spec,
                "{k} survives display then parse"
            );
        }
    }
}
