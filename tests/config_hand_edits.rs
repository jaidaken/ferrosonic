//! A settings change writes its own keys and keeps hand edits to the rest of the file.

mod common;

use common::TestDaemon;
use ferrosonic::config::{paths, RepeatMode};
use ferrosonic::io_util::atomic_write_bytes;
use serial_test::serial;

type R = Result<(), Box<dyn std::error::Error>>;

const EDITED: &str = "\
# my server
BaseURL = \"https://edited\" # moved last week
RateSwitchDelayMs = 750
Theme = \"Nord\" # night
ConfigVersion = 1

[keys]
quit = \"x\"
";

fn put(text: &str) -> Result<std::path::PathBuf, Box<dyn std::error::Error>> {
    let path = paths::config_file().ok_or("no config path")?;
    atomic_write_bytes(&path, text.as_bytes())?;
    Ok(path)
}

#[tokio::test]
#[serial]
async fn a_settings_change_keeps_hand_edits_and_comments() -> R {
    let td = TestDaemon::new().await;
    let path = put(EDITED)?;
    td.core.set_theme("Dracula").await?;
    td.core.set_volume(40).await?;
    let text = std::fs::read_to_string(&path)?;
    let expected = EDITED
        .replace("\"Nord\"", "\"Dracula\"")
        .replace("ConfigVersion = 1\n", "ConfigVersion = 1\nVolume = 40\n");
    assert_eq!(text, expected);
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_file_that_does_not_parse_is_left_alone() -> R {
    let td = TestDaemon::new().await;
    let path = put("Theme = \"Nord\nVolume = 3\n")?;
    let before = td.state.read().await.config.repeat_mode;
    assert!(td.core.set_repeat_mode(RepeatMode::One).await.is_err());
    assert_eq!(
        std::fs::read_to_string(&path)?,
        "Theme = \"Nord\nVolume = 3\n"
    );
    assert_eq!(td.state.read().await.config.repeat_mode, before);
    Ok(())
}

#[tokio::test]
#[serial]
async fn an_old_file_is_migrated_by_the_first_change() -> R {
    let td = TestDaemon::new().await;
    let path = put("CavaLowFreq = 50\nCavaHighFreq = 9000\n")?;
    td.core.set_theme("Dracula").await?;
    let text = std::fs::read_to_string(&path)?;
    assert!(text.contains("ConfigVersion = "), "{text}");
    assert!(text.contains("CavaHighFreq = 9000"), "{text}");
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_server_save_wins_over_a_hand_edit_of_the_server() -> R {
    let td = TestDaemon::new().await;
    let path = put(EDITED)?;
    let (url, user) = {
        let state = td.state.read().await;
        (state.config.base_url.clone(), state.config.username.clone())
    };
    td.core
        .update_server_config(&url, &user, &"pw".into())
        .await?;
    let text = std::fs::read_to_string(&path)?;
    assert!(text.contains(&format!("BaseURL = \"{url}\"")), "{text}");
    assert!(text.contains("RateSwitchDelayMs = 750"), "{text}");
    Ok(())
}
