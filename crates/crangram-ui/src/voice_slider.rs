use cranpose::prelude::{Modifier, Slider, SliderSpec, composable, rememberMutableStateOf};

// Only a completed gesture should restart the decoder or rescan the recorded samples.
#[composable]
pub(crate) fn VoiceSlider(
    modifier: Modifier,
    value: f32,
    limits: (f32, f32),
    spec: SliderSpec,
    commit: impl Fn(f32) + 'static,
    draw: impl Fn(f32) + 'static,
) {
    let pending = rememberMutableStateOf(|| None::<f32>);
    let current = pending.get().unwrap_or(value).clamp(limits.0, limits.1);
    Slider(
        modifier,
        current,
        move |next| pending.set(Some(next)),
        move || {
            if let Some(next) = pending.get_non_reactive() {
                pending.set(None);
                commit(next.clamp(limits.0, limits.1));
            }
        },
        spec,
        move |scope| draw(scope.value()),
    );
}
