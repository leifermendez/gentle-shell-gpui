//! Motion preferences and power limits for generative UI.

pub mod preview;

use std::time::Duration;

use gpui_kit::*;

use crate::platform::power::{self, Power};
use crate::shared::themes;

/// Keep the original `backdropMotion` key so existing preferences still apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Motion {
    Fluid,
    Smooth,
    #[default]
    Calm,
    Still,
}

impl Motion {
    const KEY: &str = "backdropMotion";
    pub const ALL: [Motion; 4] = [Motion::Fluid, Motion::Smooth, Motion::Calm, Motion::Still];

    /// What the choice is called, as the catalog key of its label.
    pub fn label_key(self) -> &'static str {
        match self {
            Motion::Fluid => "settings.appearance.theme.motion_fluid",
            Motion::Smooth => "settings.appearance.theme.motion_smooth",
            Motion::Calm => "settings.appearance.theme.motion_calm",
            Motion::Still => "settings.appearance.theme.motion_still",
        }
    }

    /// One line for Configuration, next to the choice: what it does, as the
    /// catalog key of its summary.
    pub fn summary_key(self) -> &'static str {
        match self {
            Motion::Fluid => "settings.appearance.theme.motion_summary_fluid",
            Motion::Smooth => "settings.appearance.theme.motion_summary_smooth",
            Motion::Calm => "settings.appearance.theme.motion_summary_calm",
            Motion::Still => "settings.appearance.theme.motion_summary_still",
        }
    }

    /// What the settings file calls it (it was already saved before the
    /// interface had a language, so the value stays the same).
    fn id(self) -> &'static str {
        match self {
            Motion::Fluid => "fluid",
            Motion::Smooth => "smooth",
            Motion::Calm => "calm",
            Motion::Still => "still",
        }
    }

    /// Its name in a diagnostics recording (`features::diagnostics`), which
    /// maintainers read: not interface text, so it is not translated. The row
    /// draws [`Motion::label_key`].
    pub fn label(self) -> &'static str {
        match self {
            Motion::Fluid => "Fluid",
            Motion::Smooth => "Smooth",
            Motion::Calm => "Calm",
            Motion::Still => "Still",
        }
    }
}

struct MotionChoice(Motion);

impl Global for MotionChoice {}

/// The machine's power state, polled every [`POWER_POLL`].
struct PowerNow(Power);

impl Global for PowerNow {}

/// How often the power state is read again.
const POWER_POLL: Duration = Duration::from_secs(20);

/// Whether motion keeps running while the window is in the background, the
/// person's choice in Configuration › Appearance, saved as
/// `animateWhenUnfocused` (`true` or `false`) in the app's settings file.
/// Missing means off: motion rests while the window is behind.
const UNFOCUSED_KEY: &str = "animateWhenUnfocused";

struct UnfocusedChoice(bool);

impl Global for UnfocusedChoice {}

/// The saved [`UNFOCUSED_KEY`]: off unless it is `true`.
fn read_animate_unfocused(path: &std::path::Path) -> bool {
    themes::read_key(path, UNFOCUSED_KEY)
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

/// Read the saved motion preferences and keep following the power state.
pub fn init(cx: &mut App) {
    let store = themes::store_path();
    let saved = store
        .as_ref()
        .and_then(|path| themes::read_key(path, Motion::KEY))
        .and_then(|value| {
            let name = value.as_str()?;
            Motion::ALL
                .into_iter()
                .find(|m| m.id().eq_ignore_ascii_case(name))
        })
        .unwrap_or_default();
    cx.set_global(MotionChoice(saved));
    cx.set_global(UnfocusedChoice(
        store.as_deref().is_some_and(read_animate_unfocused),
    ));
    cx.set_global(PowerNow(power::current()));
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(POWER_POLL).await;
            crate::shared::diagnostics::tick();
            let now = cx
                .background_executor()
                .spawn(async { power::current() })
                .await;
            cx.update(|cx| {
                if cx.global::<PowerNow>().0 != now {
                    cx.set_global(PowerNow(now));
                    cx.refresh_windows();
                }
            });
        }
    })
    .detach();
}

/// The person's motion preference, before power limits.
pub fn motion(cx: &App) -> Motion {
    cx.try_global::<MotionChoice>()
        .map_or_else(Motion::default, |m| m.0)
}

/// On battery Fluid and Smooth slow to Calm; saving power (Low Power Mode,
/// battery saver) stops motion.
pub fn motion_now(cx: &App) -> Motion {
    let power = cx
        .try_global::<PowerNow>()
        .map_or_else(Power::default, |p| p.0);
    eased(motion(cx), power)
}

fn eased(motion: Motion, power: Power) -> Motion {
    match (motion, power) {
        (_, Power::Saving) => Motion::Still,
        (Motion::Fluid | Motion::Smooth, Power::Battery) => Motion::Calm,
        (motion, _) => motion,
    }
}

/// The catalog key explaining why motion is currently limited, if it is.
pub fn power_note_key(cx: &App) -> Option<&'static str> {
    let power = cx
        .try_global::<PowerNow>()
        .map_or_else(Power::default, |p| p.0);
    (motion_now(cx) != motion(cx)).then_some(match power {
        Power::Saving => "settings.appearance.theme.motion_note_saving",
        _ => "settings.appearance.theme.motion_note_battery",
    })
}

/// Choose and save the motion preference.
pub fn set_motion(motion: Motion, cx: &mut App) {
    cx.set_global(MotionChoice(motion));
    cx.refresh_windows();
    if let Some(path) = themes::store_path() {
        cx.background_executor()
            .spawn(async move {
                let value = serde_json::Value::String(motion.id().to_string());
                let _ = themes::write_key(&path, Motion::KEY, value);
            })
            .detach();
    }
}

/// Whether motion keeps running while the window is in the background, by
/// the person's choice.
pub fn animate_unfocused(cx: &App) -> bool {
    cx.try_global::<UnfocusedChoice>().is_some_and(|c| c.0)
}

/// Choose and save whether motion keeps running while the window is in the
/// background.
pub fn set_animate_unfocused(on: bool, cx: &mut App) {
    cx.set_global(UnfocusedChoice(on));
    cx.refresh_windows();
    if let Some(path) = themes::store_path() {
        cx.background_executor()
            .spawn(async move {
                let _ = themes::write_key(&path, UNFOCUSED_KEY, on.into());
            })
            .detach();
    }
}

/// Whether a window lets looping motion run: it is in front, or the person
/// chose to keep motion going behind it.
pub fn lets_move(window_active: bool, animate_unfocused: bool) -> bool {
    window_active || animate_unfocused
}

/// [`lets_move`] for `window` now.
pub fn window_lets_move(window: &Window, cx: &App) -> bool {
    lets_move(window.is_window_active(), animate_unfocused(cx))
}

#[cfg(test)]
mod tests {
    use super::{Motion, Power, UNFOCUSED_KEY, eased, lets_move, read_animate_unfocused};

    #[test]
    fn a_window_behind_rests_motion_unless_the_person_keeps_it() {
        // Off (the default): only a window in front lets motion run.
        assert!(lets_move(true, false));
        assert!(!lets_move(false, false));
        // On: a window behind keeps it running too.
        assert!(lets_move(false, true));
        assert!(lets_move(true, true));
    }

    #[test]
    fn power_limits_never_increase_motion() {
        assert_eq!(eased(Motion::Fluid, Power::Saving), Motion::Still);
        assert_eq!(eased(Motion::Smooth, Power::Battery), Motion::Calm);
        assert_eq!(eased(Motion::Still, Power::Battery), Motion::Still);
        assert_eq!(eased(Motion::Still, Power::Plugged), Motion::Still);
    }

    #[test]
    fn animate_when_unfocused_is_off_until_saved_on() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "gentle-backdrop-unfocused-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        // No file, then a file without the key: off.
        assert!(!read_animate_unfocused(&path));
        crate::shared::themes::write_key(&path, "theme", "BBC Shell".into()).unwrap();
        assert!(!read_animate_unfocused(&path));
        crate::shared::themes::write_key(&path, UNFOCUSED_KEY, true.into()).unwrap();
        assert!(read_animate_unfocused(&path));
        crate::shared::themes::write_key(&path, UNFOCUSED_KEY, false.into()).unwrap();
        assert!(!read_animate_unfocused(&path));
        let _ = std::fs::remove_dir_all(dir);
    }
}
