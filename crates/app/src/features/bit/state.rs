//! LAYER: Application
//! BigO: O(n) score:3
//! keywords: [BitMascot, Form, RunExtensionCommand]
//! GOAL: Hold one tab's Bit state and send its refresh and settings commands.
//! What one tab's Bit holds while the app runs: the last state its
//! extension published, where the avatar was dragged, whether the bubble or
//! the settings panel is open, and the panel's form. Actions go to the tab's
//! backend through [`SessionView::run_extension_command`].

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gentle_core::bit::{self, FormError, Position, Refresh, Snapshot, State};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use crate::features::session::SessionView;

/// Where the avatar starts, px from the conversation's top-left corner.
pub(super) const DEFAULT_POS: Position = Position {
    left: 24.,
    top: 24.,
};
/// "Summarizing…" gives up after this without a new summary.
const PENDING_FOR: Duration = Duration::from_secs(60);

/// One tab's Bit, drawn over its conversation once its extension published
/// a state.
pub struct BitMascot {
    session: WeakEntity<SessionView>,
    pub(super) snapshot: Option<Snapshot>,
    /// The state last shown, so the bubble opens once per wait.
    last_state: Option<State>,
    /// Where the person dragged the avatar; the drawn spot is this, clamped
    /// to the conversation as it is now (the choice survives a narrow pane).
    pub(super) pos: Option<Position>,
    pub(super) open: bool,
    pub(super) panel: Option<Form>,
    /// A refresh was asked for the summary written at this time.
    pending: Option<(Option<f64>, Instant)>,
    pub(super) saving: bool,
    /// Why the last action failed, shown in the bubble.
    pub(super) note: Option<String>,
    /// The conversation's bounds in the window, measured each frame.
    pub(super) area: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where in the avatar the pointer took it, for a drag.
    pub(super) grab: Rc<Cell<Point<Pixels>>>,
}

/// The settings panel's draft.
pub(super) struct Form {
    pub auto: bool,
    pub model: Option<String>,
    pub refresh: Refresh,
    pub cap: Entity<InputState>,
    pub error: Option<FormError>,
    _subscription: Subscription,
}

impl BitMascot {
    pub fn new(session: WeakEntity<SessionView>) -> Self {
        Self {
            session,
            snapshot: None,
            last_state: None,
            pos: None,
            open: false,
            panel: None,
            pending: None,
            saving: false,
            note: None,
            area: Rc::default(),
            grab: Rc::default(),
        }
    }

    /// The state last received, if any.
    #[cfg(test)]
    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.snapshot.as_ref()
    }

    /// Whether Bit shows at all: its extension published a state.
    pub fn shown(&self) -> bool {
        self.snapshot.is_some()
    }

    /// A record of the `gentle-bit.state` widget: its first line, or none
    /// when the extension cleared it (which hides Bit).
    pub fn receive(&mut self, line: Option<&str>, cx: &mut Context<Self>) {
        let Some(next) = line.and_then(bit::parse_state) else {
            self.snapshot = None;
            self.last_state = None;
            self.open = false;
            self.panel = None;
            self.pending = None;
            cx.notify();
            return;
        };
        self.open = bit::next_open(self.last_state, next.state, self.open);
        self.last_state = Some(next.state);
        if self
            .pending
            .is_some_and(|(at, _)| next.updated_at != at || next.error.is_some())
        {
            self.pending = None;
        }
        self.snapshot = Some(next);
        cx.notify();
    }

    /// A refresh is out and no new summary came back yet.
    pub(super) fn summarizing(&self) -> bool {
        self.pending
            .is_some_and(|(_, since)| since.elapsed() < PENDING_FOR)
    }

    pub(super) fn toggle(&mut self, cx: &mut Context<Self>) {
        self.open = !self.open;
        cx.notify();
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }

    /// The avatar follows the pointer at `pointer` (window coordinates),
    /// kept inside the conversation.
    pub(super) fn drag_to(&mut self, pointer: Point<Pixels>, avatar: f32, cx: &mut Context<Self>) {
        let Some(area) = self.area.get() else {
            return;
        };
        let grab = self.grab.get();
        let at = Position {
            left: f32::from(pointer.x - area.origin.x - grab.x),
            top: f32::from(pointer.y - area.origin.y - grab.y),
        };
        let next = bit::clamp_position(at, avatar, super::view::area_of(area));
        if self.pos != Some(next) {
            self.pos = Some(next);
            cx.notify();
        }
    }

    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        let at = self.snapshot.as_ref().and_then(|s| s.updated_at);
        self.pending = Some((at, Instant::now()));
        self.note = None;
        self.send(bit::refresh_command(), cx, |this, result, _| {
            if let Err(error) = result {
                this.pending = None;
                this.note = Some(error);
            }
        });
        cx.notify();
    }

    /// Opens the settings panel on the current settings: with Auto on, the
    /// row Auto picks is the one marked.
    pub(super) fn open_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let settings = &snapshot.settings;
        let auto = settings.is_auto();
        let model = if auto {
            snapshot.auto_provider().map(|p| p.id.clone())
        } else {
            Some(settings.model.clone())
        };
        let cap_text = format!("{}", settings.daily_cap_usd);
        let cap = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("2")
                .default_value(cap_text)
        });
        let subscription = cx.subscribe(&cap, |this, _, event: &InputEvent, cx| match event {
            InputEvent::PressEnter { .. } => this.save(cx),
            InputEvent::Change => {
                if let Some(form) = &mut this.panel {
                    form.error = None;
                }
                cx.notify();
            }
            _ => {}
        });
        self.panel = Some(Form {
            auto,
            model,
            refresh: settings.refresh,
            cap,
            error: None,
            _subscription: subscription,
        });
        self.open = false;
        cx.notify();
    }

    pub(super) fn close_panel(&mut self, cx: &mut Context<Self>) {
        self.panel = None;
        cx.notify();
    }

    pub(super) fn pick_auto(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.panel {
            form.auto = true;
            form.error = None;
        }
        cx.notify();
    }

    pub(super) fn pick_model(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.panel {
            form.auto = false;
            form.model = Some(id);
            form.error = None;
        }
        cx.notify();
    }

    pub(super) fn pick_refresh(&mut self, refresh: Refresh, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.panel {
            form.refresh = refresh;
        }
        cx.notify();
    }

    /// Sends the form's settings, or says why it can't.
    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(form) = &mut self.panel else {
            return;
        };
        let cap = form.cap.read(cx).value();
        let settings =
            match bit::settings_from_form(form.auto, form.model.as_deref(), form.refresh, &cap) {
                Ok(settings) => settings,
                Err(error) => {
                    form.error = Some(error);
                    cx.notify();
                    return;
                }
            };
        self.saving = true;
        self.note = None;
        self.send(bit::settings_command(&settings), cx, |this, result, _| {
            this.saving = false;
            match result {
                Ok(()) => this.panel = None,
                Err(error) => this.note = Some(error),
            }
        });
        cx.notify();
    }

    /// Runs `text` on the tab's backend; `after` gets its outcome.
    fn send(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
        after: impl FnOnce(&mut Self, Result<(), String>, &mut Context<Self>) + 'static,
    ) {
        let Some(session) = self.session.upgrade() else {
            return;
        };
        let this = cx.entity().downgrade();
        session.update(cx, |session, cx| {
            session.run_extension_command(text, cx, move |result, cx| {
                let _ = this.update(cx, |this, cx| {
                    after(this, result, cx);
                    cx.notify();
                });
            });
        });
    }
}
