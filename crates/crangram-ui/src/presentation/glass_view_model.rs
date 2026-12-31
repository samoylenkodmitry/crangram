// ViewModel of the glass panel: the numbers of the glass, what the sliders change and what the app
// shows.

use std::{rc::Rc, time::Duration};

use coroflow::{FlowExt, MainScope, MutableStateFlow, StateFlow};

use crate::data::{AppServices, GlassChoice, GlassKnob, GlassStyle, GlassTarget, GlassTuning};

const SAVE_AFTER: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlassPanel {
    Closed,
    /// Only the title bar shows, so the whole app is in view.
    Folded,
    Open,
}

/// Which glass the app shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlassShown {
    Tuned,
    Shipped,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlassPanelState {
    pub(crate) panel: GlassPanel,
    pub(crate) target: GlassTarget,
    pub(crate) shown: GlassShown,
    pub(crate) choice: GlassChoice,
}

pub(crate) struct GlassViewModel {
    state: MutableStateFlow<GlassPanelState>,
    glass: MutableStateFlow<GlassTuning>,
    _scope: MainScope,
}

impl GlassViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices) -> Self {
        let store = Rc::clone(&services.glass);
        let choice = GlassChoice::from_text(&store.load());
        let state = MutableStateFlow::new(GlassPanelState {
            panel: GlassPanel::Closed,
            target: GlassTarget::All,
            shown: GlassShown::Tuned,
            choice,
        });
        let changes = state.as_state_flow();
        scope.launch(async move {
            changes
                .map(|state: GlassPanelState| state.choice)
                .distinct_until_changed()
                .skip(1)
                .debounce(SAVE_AFTER)
                .collect(move |choice| store.save(&choice.to_text()))
                .await;
        });
        Self {
            state,
            glass: MutableStateFlow::new(choice.tuning()),
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<GlassPanelState> {
        self.state.as_state_flow()
    }

    /// The glass that the app draws.
    pub(crate) fn glass(&self) -> StateFlow<GlassTuning> {
        self.glass.as_state_flow()
    }

    pub(crate) fn on_show(&self, panel: GlassPanel) {
        self.change(|state| {
            state.panel = panel;
            // The app never keeps the shipped glass on screen without the panel that says so.
            if panel == GlassPanel::Closed {
                state.shown = GlassShown::Tuned;
            }
        });
    }

    /// Draws the app in `style` with the numbers that the user gave this style.
    pub(crate) fn on_style(&self, style: GlassStyle) {
        self.change(|state| state.choice.style = style);
    }

    pub(crate) fn on_target(&self, target: GlassTarget) {
        self.change(|state| state.target = target);
    }

    pub(crate) fn on_compare(&self, shown: GlassShown) {
        self.change(|state| state.shown = shown);
    }

    pub(crate) fn on_change(&self, knob: GlassKnob, value: f32) {
        self.change(|state| {
            state.shown = GlassShown::Tuned;
            state.choice.tuning_mut().set(state.target, knob, value);
        });
    }

    pub(crate) fn on_restore(&self, knob: GlassKnob) {
        self.change(|state| state.choice.tuning_mut().restore(state.target, knob));
    }

    /// Gives every knob of the chosen surfaces its shipped value.
    pub(crate) fn on_restore_all(&self) {
        self.change(|state| {
            for knob in GlassKnob::ALL {
                state.choice.tuning_mut().restore(state.target, knob);
            }
        });
    }

    fn change(&self, change: impl FnOnce(&mut GlassPanelState)) {
        let mut state = self.state.value();
        change(&mut state);
        self.state.set(state);
        self.glass.set(match state.shown {
            GlassShown::Tuned => state.choice.tuning(),
            GlassShown::Shipped => GlassTuning::shipped(state.choice.style),
        });
    }
}
