//! Settings and join completion share the same live projection. The join's
//! original VoiceOptions stay fixed across retries. Only the latest live
//! controls are applied once capture is ready.
use crate::prefs::Preferences;
use dioxus::prelude::*;
use std::rc::Rc;
use voice_engine::Voice;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    NoiseGate,
    SpeechGate,
    EchoCancellation,
    AutomaticGain,
    NoiseCancellation,
    EnhancedIsolation,
    Compressor,
    Expander,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Timing {
    Live,
    NextJoin,
    BrowserNoiseCancellation,
}

impl Control {
    fn timing(self, browser: bool) -> Timing {
        match self {
            Self::NoiseCancellation if browser => Timing::BrowserNoiseCancellation,
            Self::NoiseGate | Self::NoiseCancellation | Self::EnhancedIsolation => Timing::Live,
            Self::SpeechGate
            | Self::EchoCancellation
            | Self::AutomaticGain
            | Self::Compressor
            | Self::Expander => Timing::NextJoin,
        }
    }

    pub fn help(self, description: &str) -> String {
        let timing = match self.timing(cfg!(target_arch = "wasm32")) {
            Timing::Live => "Changes apply immediately.",
            Timing::NextJoin => "Applies on the next join.",
            Timing::BrowserNoiseCancellation => {
                "RNNoise changes apply immediately. Browser noise suppression applies on the next join."
            }
        };
        format!("{description} {timing}")
    }

    fn edit(self, saved: &mut Preferences, checked: bool) {
        match self {
            Self::NoiseGate => saved.microphone.noise_gate = checked,
            Self::SpeechGate => saved.microphone.speech_gate = checked,
            Self::EchoCancellation => saved.microphone.echo_cancellation = checked,
            Self::AutomaticGain => saved.microphone.automatic_gain = checked,
            Self::NoiseCancellation => saved.microphone.voice_isolation = checked,
            Self::EnhancedIsolation => saved.microphone.enhanced_isolation = checked,
            Self::Compressor => saved.microphone_dynamics.compressor = checked,
            Self::Expander => saved.microphone_dynamics.expander = checked,
        }
    }

    pub fn set(
        self,
        preferences: Signal<Preferences>,
        voice: Signal<Option<Rc<Voice>>>,
        checked: bool,
    ) {
        update(preferences, voice, self, |saved| self.edit(saved, checked));
    }
}

pub fn set_threshold(
    preferences: Signal<Preferences>,
    voice: Signal<Option<Rc<Voice>>>,
    dbfs: i32,
) {
    let dbfs = dbfs.clamp(voice_engine::MIN_GATE_DBFS, voice_engine::MAX_GATE_DBFS);
    if preferences.peek().microphone.gate_threshold_dbfs == dbfs {
        return;
    }
    update(preferences, voice, Control::NoiseGate, |saved| {
        saved.microphone.gate_threshold_dbfs = dbfs;
    });
}

fn update(
    mut preferences: Signal<Preferences>,
    voice: Signal<Option<Rc<Voice>>>,
    control: Control,
    edit: impl FnOnce(&mut Preferences),
) {
    let live = {
        let mut current = preferences.write();
        edit(&mut current);
        current.save();
        current.microphone.live()
    };
    if control.timing(cfg!(target_arch = "wasm32")) != Timing::NextJoin {
        let active = voice.peek().clone();
        if let Some(active) = active {
            // Browser capture exposes a denoise parameter only with RNNoise.
            active.apply_live_microphone(live);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_during_retries_only_refresh_live_controls() {
        let mut saved = Preferences::default();
        Control::NoiseGate.edit(&mut saved, true);
        let joining = voice_engine::VoiceOptions {
            microphone: saved.microphone,
            microphone_dynamics: saved.microphone_dynamics,
            ..Default::default()
        };
        Control::SpeechGate.edit(&mut saved, false);
        Control::EchoCancellation.edit(&mut saved, false);
        Control::AutomaticGain.edit(&mut saved, false);
        Control::Compressor.edit(&mut saved, true);
        Control::Expander.edit(&mut saved, true);
        assert_eq!(saved.microphone.live(), joining.microphone.live());
        saved.microphone.gate_threshold_dbfs = -24;
        assert_ne!(saved.microphone.live(), joining.microphone.live());
        let expected = voice_engine::MicrophoneSettings {
            gate_threshold_dbfs: -24,
            ..joining.microphone
        };
        assert_eq!(saved.microphone.live(), expected.live());
        assert!(joining.microphone.speech_gate);
        assert!(!joining.microphone_dynamics.compressor);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn every_live_switch_reaches_the_current_capture() {
        for control in [
            Control::NoiseGate,
            Control::NoiseCancellation,
            Control::EnhancedIsolation,
        ] {
            let mut saved = Preferences::default();
            control.edit(&mut saved, false);
            let off = saved.microphone.live();
            control.edit(&mut saved, true);
            assert_ne!(saved.microphone.live(), off, "{control:?}");
        }
    }

    #[test]
    fn only_browser_noise_cancellation_depends_on_the_capture_engine() {
        use Control::*;
        for browser in [true, false] {
            for control in [
                SpeechGate,
                EchoCancellation,
                AutomaticGain,
                Compressor,
                Expander,
            ] {
                assert_eq!(control.timing(browser), Timing::NextJoin);
            }
            assert_eq!(NoiseGate.timing(browser), Timing::Live);
        }
        assert_eq!(EnhancedIsolation.timing(false), Timing::Live);
        assert_eq!(NoiseCancellation.timing(false), Timing::Live);
        assert_eq!(
            NoiseCancellation.timing(true),
            Timing::BrowserNoiseCancellation
        );
    }
}
