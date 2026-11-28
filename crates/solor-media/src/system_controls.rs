//! System media controls for an application-selected player.
use anyhow::Result;
use solor_media_core::MediaControls;

#[cfg(target_os = "linux")]
mod linux;

/// Publishes a player's transport controls and metadata to the operating system.
/// `session_id` identifies this player instance and `display_name` is shown to the user.
/// Dropping the future ends the integration. Targets without an implementation
/// return an [`std::io::ErrorKind::Unsupported`] error.
pub async fn publish(
    player: &impl MediaControls,
    session_id: &str,
    display_name: &str,
) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        linux::publish(player, session_id, display_name).await
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (player, session_id, display_name);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "system media controls are unavailable on this target",
        )
        .into())
    }
}
