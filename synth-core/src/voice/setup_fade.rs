//! The short silence in which an engine sets its layers up anew.

/// Frames a fade takes, each way.
pub const SETUP_FADE_FRAMES: usize = 256;

/// What an engine does in a silent block, see [`SetupFade::begin_block`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupStep {
    /// Reset the voices. The next block configures.
    Reset,
    /// Give the layers their voices, program and held keys.
    Configure,
    /// Both in this block.
    ResetAndConfigure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    FadeOut,
    /// Silent, and nothing is set up yet.
    Silent,
    /// Second silent block of a staged setup: the voices are reset and wait to
    /// be configured.
    Reset,
    FadeIn,
}

/// Fades the output out, says when to set the layers up, and fades it in again.
///
/// The engine calls [`Self::begin_block`] once per block and multiplies each
/// frame by [`Self::next_gain`]. It is `Copy`, so a render that plans ahead can
/// run a copy to see where the silence begins.
#[derive(Debug, Clone, Copy)]
pub struct SetupFade {
    state: State,
    gain: f32,
    loads_program: bool,
    staged: bool,
}

impl Default for SetupFade {
    fn default() -> Self {
        Self {
            state: State::Idle,
            gain: 1.0,
            loads_program: false,
            staged: false,
        }
    }
}

impl SetupFade {
    /// Splits the setup over two silent blocks instead of one: the first resets,
    /// the second configures. For hosts whose block cannot hold both.
    pub fn set_staged(&mut self, staged: bool) {
        self.staged = staged;
    }

    /// Fades out to set the layers up.
    pub fn request(&mut self) {
        if !self.is_silent() {
            self.state = State::FadeOut;
        }
    }

    /// As [`Self::request`], for a program that waits to be loaded in the
    /// silence.
    pub fn request_program(&mut self) {
        self.loads_program = true;
        self.request();
    }

    /// Whether a program waits for the silence. The fade must then finish even
    /// if the layers stay as they are.
    pub const fn loads_program(&self) -> bool {
        self.loads_program
    }

    /// Fades back in without a setup, unless the voices are already reset or a
    /// program waits.
    pub fn cancel(&mut self) {
        if self.is_reset() || self.loads_program {
            return;
        }
        self.state = if self.gain >= 1.0 {
            State::Idle
        } else {
            State::FadeIn
        };
    }

    /// Whether the output is silent until the layers are set up.
    #[inline]
    pub const fn is_silent(&self) -> bool {
        matches!(self.state, State::Silent | State::Reset)
    }

    /// Whether the voices are reset and not yet configured, between the two
    /// blocks of a staged setup.
    pub const fn is_reset(&self) -> bool {
        matches!(self.state, State::Reset)
    }

    pub const fn is_idle(&self) -> bool {
        matches!(self.state, State::Idle)
    }

    /// Whether the layers are still to be set up. After it, while the output
    /// fades in, they are already as they will stay.
    pub const fn awaits_setup(&self) -> bool {
        matches!(self.state, State::FadeOut | State::Silent | State::Reset)
    }

    /// What to do in this block instead of rendering it, or `None` to render.
    ///
    /// After it has configured the layers, the engine calls [`Self::fade_in`].
    #[inline]
    pub fn begin_block(&mut self) -> Option<SetupStep> {
        match self.state {
            State::Silent if self.staged => {
                self.state = State::Reset;
                Some(SetupStep::Reset)
            }
            State::Silent => Some(SetupStep::ResetAndConfigure),
            State::Reset => Some(SetupStep::Configure),
            State::Idle | State::FadeOut | State::FadeIn => None,
        }
    }

    /// Fades in from silence, with the layers set up.
    pub fn fade_in(&mut self) {
        self.gain = 0.0;
        self.state = State::FadeIn;
        self.loads_program = false;
    }

    /// Ends the fade at once at full level, for layers set up without one.
    pub fn finish(&mut self) {
        self.gain = 1.0;
        self.state = State::Idle;
        self.loads_program = false;
    }

    /// The gain of the next frame.
    #[inline(always)]
    pub fn next_gain(&mut self) -> f32 {
        let step = 1.0 / SETUP_FADE_FRAMES as f32;
        match self.state {
            State::Idle => self.gain = 1.0,
            State::FadeOut => {
                self.gain = (self.gain - step).max(0.0);
                if self.gain == 0.0 {
                    self.state = State::Silent;
                }
            }
            State::Silent | State::Reset => {}
            State::FadeIn => {
                self.gain = (self.gain + step).min(1.0);
                if self.gain == 1.0 {
                    self.state = State::Idle;
                }
            }
        }
        self.gain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn silenced(staged: bool) -> SetupFade {
        let mut fade = SetupFade::default();
        fade.set_staged(staged);
        fade.request();
        for _ in 0..SETUP_FADE_FRAMES {
            assert!(!fade.is_silent());
            fade.next_gain();
        }
        assert!(fade.is_silent());
        fade
    }

    #[test]
    fn a_setup_takes_a_fade_out_and_a_fade_in() {
        let mut fade = silenced(false);
        assert_eq!(fade.next_gain(), 0.0);
        assert_eq!(fade.begin_block(), Some(SetupStep::ResetAndConfigure));
        fade.fade_in();
        assert_eq!(fade.begin_block(), None);
        let mut last = 0.0;
        for _ in 0..SETUP_FADE_FRAMES {
            assert!(!fade.is_idle());
            let gain = fade.next_gain();
            assert!(gain > last);
            last = gain;
        }
        assert_eq!(last, 1.0);
        assert!(fade.is_idle());
    }

    #[test]
    fn a_staged_setup_takes_two_blocks() {
        let mut fade = silenced(true);
        assert_eq!(fade.begin_block(), Some(SetupStep::Reset));
        assert!(fade.is_reset() && fade.is_silent() && fade.awaits_setup());
        assert_eq!(fade.begin_block(), Some(SetupStep::Configure));
        fade.fade_in();
        assert!(!fade.is_silent() && !fade.awaits_setup());
    }

    #[test]
    fn a_cancelled_fade_returns_from_where_it_was() {
        let mut fade = SetupFade::default();
        assert!(!fade.awaits_setup());
        fade.request();
        assert!(fade.awaits_setup());
        fade.cancel();
        assert!(fade.is_idle(), "nothing had faded yet");
        fade.request();
        let faded = (0..10).map(|_| fade.next_gain()).last().unwrap();
        fade.cancel();
        assert!(fade.next_gain() > faded);
        assert_eq!(fade.begin_block(), None);
    }

    #[test]
    fn reset_voices_are_configured_even_if_cancelled() {
        let mut fade = silenced(true);
        fade.begin_block();
        fade.cancel();
        fade.request();
        assert_eq!(fade.begin_block(), Some(SetupStep::Configure));
    }

    #[test]
    fn a_waiting_program_cannot_be_cancelled() {
        let mut fade = SetupFade::default();
        fade.request_program();
        fade.cancel();
        assert!(!fade.is_idle() && fade.loads_program());
        for _ in 0..SETUP_FADE_FRAMES {
            fade.next_gain();
        }
        assert_eq!(fade.begin_block(), Some(SetupStep::ResetAndConfigure));
    }

    #[test]
    fn a_program_waits_until_the_layers_are_set_up() {
        let mut fade = SetupFade::default();
        fade.set_staged(true);
        fade.request_program();
        assert!(fade.loads_program());
        fade.fade_in();
        assert!(!fade.loads_program());
        fade.request_program();
        fade.finish();
        assert!(fade.is_idle() && !fade.loads_program());
        assert!(fade.staged, "how to set up is not part of the fade");
    }
}
