//! Tiny 8-bit sound effects, synthesised with Web Audio (square and triangle
//! oscillators, short envelopes). No audio files. Quiet by design, created on the
//! first user gesture (browsers block audio before one), and switchable off; the
//! choice is remembered per browser.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sfx {
    /// A lever detent.
    Tick,
    /// The lever reaching a pole.
    Clunk,
    /// Next question.
    Next,
    /// Back a question.
    Back,
    /// A card picked.
    Coin,
    /// The five directions arrive.
    Reveal,
    /// A favourite marked.
    Heart,
    /// The brand is accepted.
    Fanfare,
}

#[cfg(feature = "hydrate")]
const KEY: &str = "jugg.sfx";

/// Sound on unless the owner switched it off.
pub fn enabled() -> bool {
    #[cfg(feature = "hydrate")]
    {
        let off = web_sys::window().and_then(|w| w.local_storage().ok().flatten()).and_then(|s| s.get_item(KEY).ok().flatten());
        return off.as_deref() != Some("off");
    }
    #[cfg(not(feature = "hydrate"))]
    true
}

pub fn set_enabled(on: bool) {
    #[cfg(feature = "hydrate")]
    if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = s.set_item(KEY, if on { "on" } else { "off" });
    }
    #[cfg(not(feature = "hydrate"))]
    let _ = on;
}

pub fn play(s: Sfx) {
    #[cfg(feature = "hydrate")]
    imp::play(s);
    #[cfg(not(feature = "hydrate"))]
    let _ = s;
}

#[cfg(feature = "hydrate")]
mod imp {
    use super::Sfx;
    use std::cell::RefCell;
    use web_sys::{AudioContext, OscillatorType};

    thread_local! {
        static CTX: RefCell<Option<AudioContext>> = const { RefCell::new(None) };
    }

    /// Master level: these are UI sounds, they should sit under any music.
    const LEVEL: f32 = 0.045;

    /// (wave, start Hz, end Hz, offset s, length s, level)
    type Note = (OscillatorType, f32, f32, f64, f64, f32);

    fn notes(s: Sfx) -> Vec<Note> {
        use OscillatorType::{Square as Sq, Triangle as Tr};
        match s {
            Sfx::Tick => vec![(Sq, 1320.0, 1320.0, 0.0, 0.018, 0.5)],
            Sfx::Clunk => vec![(Tr, 180.0, 70.0, 0.0, 0.09, 1.0), (Sq, 660.0, 660.0, 0.0, 0.025, 0.35)],
            Sfx::Next => vec![(Sq, 523.25, 523.25, 0.0, 0.05, 0.6), (Sq, 783.99, 783.99, 0.055, 0.07, 0.6)],
            Sfx::Back => vec![(Sq, 659.25, 659.25, 0.0, 0.05, 0.5), (Sq, 440.0, 440.0, 0.055, 0.07, 0.5)],
            Sfx::Coin => vec![(Sq, 987.77, 987.77, 0.0, 0.06, 0.6), (Sq, 1318.51, 1318.51, 0.06, 0.16, 0.6)],
            Sfx::Heart => vec![(Tr, 880.0, 1760.0, 0.0, 0.09, 0.9)],
            Sfx::Reveal => [523.25, 659.25, 783.99, 1046.5].iter().enumerate().map(|(i, f)| (Sq, *f, *f, i as f64 * 0.075, 0.08, 0.55)).collect(),
            Sfx::Fanfare => {
                let mut v: Vec<Note> = [392.0, 523.25, 659.25, 783.99].iter().enumerate().map(|(i, f)| (Sq, *f, *f, i as f64 * 0.09, 0.09, 0.5)).collect();
                v.push((Sq, 1046.5, 1046.5, 0.36, 0.32, 0.55));
                v.push((Tr, 523.25, 523.25, 0.36, 0.32, 0.8));
                v
            }
        }
    }

    pub fn play(s: Sfx) {
        if !super::enabled() {
            return;
        }
        CTX.with(|c| {
            let mut c = c.borrow_mut();
            if c.is_none() {
                *c = AudioContext::new().ok();
            }
            let Some(ctx) = c.as_ref() else { return };
            let _ = ctx.resume();
            let now = ctx.current_time();
            for (wave, f0, f1, at, len, lvl) in notes(s) {
                let (Ok(osc), Ok(gain)) = (ctx.create_oscillator(), ctx.create_gain()) else { continue };
                osc.set_type(wave);
                let t0 = now + at;
                let _ = osc.frequency().set_value_at_time(f0, t0);
                if (f1 - f0).abs() > 0.5 {
                    let _ = osc.frequency().exponential_ramp_to_value_at_time(f1, t0 + len);
                }
                let g = gain.gain();
                let _ = g.set_value_at_time(0.0, t0);
                let _ = g.linear_ramp_to_value_at_time(LEVEL * lvl, t0 + 0.004);
                let _ = g.exponential_ramp_to_value_at_time(0.0001, t0 + len);
                let _ = osc.connect_with_audio_node(&gain);
                let _ = gain.connect_with_audio_node(&ctx.destination());
                let _ = osc.start_with_when(t0);
                let _ = osc.stop_with_when(t0 + len + 0.02);
            }
        });
    }
}
