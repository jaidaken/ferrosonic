//! `[keys]` config table: parsing, overrides, warnings, and survival across a save.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ferrosonic::app::keys::{Action, Keymap};
use ferrosonic::app::state::Page;
use ferrosonic::config::{Config, KeyValue, KeysConfig, KNOWN_CONFIG_KEYS};

fn ch(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
}

fn map_from(toml_text: &str) -> Result<(Keymap, Vec<String>), toml::de::Error> {
    let config: Config = toml::from_str(toml_text)?;
    Ok(Keymap::from_config(&config.keys))
}

#[test]
fn empty_table_gives_defaults_and_no_warning() -> Result<(), Box<dyn std::error::Error>> {
    let (map, warnings) = map_from("Theme = \"Default\"\n")?;
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(map.global_action(&ch('l')), Some(Action::Next));
    Ok(())
}

#[test]
fn override_replaces_every_default_key_of_the_action() -> Result<(), Box<dyn std::error::Error>> {
    let (map, warnings) = map_from("[keys]\npause = \"o\"\n")?;
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(map.global_action(&ch('o')), Some(Action::Pause));
    assert_eq!(map.global_action(&ch('p')), None);
    assert_eq!(map.global_action(&ch(' ')), None);
    Ok(())
}

#[test]
fn list_value_binds_several_keys() -> Result<(), Box<dyn std::error::Error>> {
    let (map, warnings) = map_from("[keys]\nnext = [\"l\", \"ctrl+n\"]\n")?;
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(map.global_action(&ch('l')), Some(Action::Next));
    let ctrl_n = KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL);
    assert_eq!(map.global_action(&ctrl_n), Some(Action::Next));
    assert_eq!(map.labels(Action::Next), ["l", "Ctrl+N"]);
    Ok(())
}

#[test]
fn swapping_two_defaults_conflicts_with_nothing() -> Result<(), Box<dyn std::error::Error>> {
    let (map, warnings) = map_from("[keys]\nnext = \"h\"\nprev = \"l\"\n")?;
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(map.global_action(&ch('h')), Some(Action::Next));
    assert_eq!(map.global_action(&ch('l')), Some(Action::Prev));
    Ok(())
}

#[test]
fn unknown_action_warns_and_changes_nothing() -> Result<(), Box<dyn std::error::Error>> {
    let (map, warnings) = map_from("[keys]\nlaunch_rocket = \"x\"\n")?;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("launch_rocket"), "{warnings:?}");
    assert_eq!(map.global_action(&ch('x')), None);
    Ok(())
}

#[test]
fn unparsable_key_warns_and_keeps_the_default() -> Result<(), Box<dyn std::error::Error>> {
    let (map, warnings) = map_from("[keys]\nnext = \"ctrl+\"\n")?;
    assert!(warnings.iter().any(|w| w.contains("next")), "{warnings:?}");
    assert_eq!(map.global_action(&ch('l')), Some(Action::Next));
    Ok(())
}

#[test]
fn one_bad_key_in_a_list_keeps_the_good_ones() -> Result<(), Box<dyn std::error::Error>> {
    let (map, warnings) = map_from("[keys]\nnext = [\"ctrl+\", \"w\"]\n")?;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(map.global_action(&ch('w')), Some(Action::Next));
    assert_eq!(map.global_action(&ch('l')), None);
    Ok(())
}

#[test]
fn non_string_value_warns_and_keeps_the_default() -> Result<(), Box<dyn std::error::Error>> {
    let (map, warnings) = map_from("[keys]\nnext = 5\n")?;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(map.global_action(&ch('l')), Some(Action::Next));
    Ok(())
}

#[test]
fn two_overrides_on_one_key_keep_the_earlier_action() -> Result<(), Box<dyn std::error::Error>> {
    let (map, warnings) = map_from("[keys]\nnext = \"x\"\nprev = \"x\"\n")?;
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("next") && w.contains("prev")),
        "{warnings:?}"
    );
    assert_eq!(map.global_action(&ch('x')), Some(Action::Next));
    assert_eq!(map.global_action(&ch('h')), Some(Action::Prev));
    Ok(())
}

#[test]
fn override_taking_a_default_key_warns_and_wins() -> Result<(), Box<dyn std::error::Error>> {
    let (map, warnings) = map_from("[keys]\nnext = \"n\"\n")?;
    assert!(
        warnings.iter().any(|w| w.contains("star_playing")),
        "{warnings:?}"
    );
    assert_eq!(map.global_action(&ch('n')), Some(Action::Next));
    Ok(())
}

#[test]
fn page_action_cannot_take_a_global_key_on_its_own_page() -> Result<(), Box<dyn std::error::Error>>
{
    let (map, warnings) = map_from("[keys]\nremove = \"q\"\n")?;
    assert!(warnings.iter().any(|w| w.contains("Queue")), "{warnings:?}");
    assert_eq!(map.page_action(Page::Queue, &ch('q')), Some(Action::Remove));
    assert_eq!(map.global_action(&ch('q')), None);
    Ok(())
}

#[test]
fn same_key_on_different_pages_is_no_conflict() -> Result<(), Box<dyn std::error::Error>> {
    let (map, warnings) = map_from("[keys]\nsave_playlist = \"t\"\nsort = \"t\"\n")?;
    assert!(
        warnings.iter().any(|w| w.contains("shuffle")),
        "t is also Queue shuffle: {warnings:?}"
    );
    assert!(
        !warnings
            .iter()
            .any(|w| w.contains("save_playlist") && w.contains("`sort`")),
        "{warnings:?}"
    );
    assert_eq!(map.page_action(Page::Library, &ch('t')), Some(Action::Sort));
    assert_eq!(
        map.page_action(Page::Queue, &ch('t')),
        Some(Action::SavePlaylist)
    );
    Ok(())
}

#[test]
fn keys_table_survives_a_save_and_load() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    let mut config = Config::new();
    config.base_url = "https://x".into();
    config.keys.insert(
        "next".into(),
        KeyValue::Many(vec!["l".into(), "ctrl+n".into()]),
    );
    config
        .keys
        .insert("pause".into(), KeyValue::One("o".into()));
    config.save_to_file(&path)?;
    let text = std::fs::read_to_string(&path)?;
    assert!(text.contains("[keys]"), "{text}");
    let loaded = Config::load_from_file(&path)?;
    assert_eq!(loaded.keys, config.keys);
    assert_eq!(loaded.base_url, "https://x");
    Ok(())
}

#[test]
fn empty_keys_table_is_not_written() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    Config::new().save_to_file(&path)?;
    assert!(!std::fs::read_to_string(&path)?.contains("keys"));
    Ok(())
}

#[test]
fn keys_is_a_known_top_level_config_key() -> Result<(), Box<dyn std::error::Error>> {
    assert!(KNOWN_CONFIG_KEYS.contains(&"keys"));
    let _: KeysConfig = KeysConfig::new();
    Ok(())
}
