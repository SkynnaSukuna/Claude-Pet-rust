//! The five-frame hand from the supplied PatPat sprite sheet, embedded in the
//! executable, and the timing shared by petting and its squash animation.

pub const HAND_SIZE: usize = 32;
const HAND_FRAMES: usize = 5;
/// One gentle pat; releasing the keys lets the current stroke finish.
const PERIOD: f32 = 0.6;
const STEPS: usize = 10;
const HAND: &[u8; HAND_FRAMES * HAND_SIZE * HAND_SIZE * 4] = include_bytes!("patpat-hand.rgba");

/// One step of the stroke. The hand and body always use the same pressure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub hand: u8,
    /// Sprite pixels above the point of contact.
    pub lift: u8,
    /// Sprite rows removed from the body, keeping its feet in place.
    pub squash: u8,
}

const FRAMES: [Frame; STEPS] = [
    Frame {
        hand: 0,
        lift: 3,
        squash: 0,
    },
    Frame {
        hand: 0,
        lift: 2,
        squash: 0,
    },
    Frame {
        hand: 1,
        lift: 1,
        squash: 0,
    },
    Frame {
        hand: 1,
        lift: 0,
        squash: 0,
    },
    Frame {
        hand: 2,
        lift: 0,
        squash: 1,
    },
    Frame {
        hand: 2,
        lift: 0,
        squash: 1,
    },
    Frame {
        hand: 3,
        lift: 0,
        squash: 1,
    },
    Frame {
        hand: 3,
        lift: 1,
        squash: 0,
    },
    Frame {
        hand: 4,
        lift: 2,
        squash: 0,
    },
    Frame {
        hand: 4,
        lift: 3,
        squash: 0,
    },
];

#[derive(Default)]
pub(crate) struct Animation {
    elapsed: Option<f32>,
    held: bool,
}

impl Animation {
    pub fn start(&mut self) {
        // Rapid clicks continue the stroke instead of keeping the hand raised.
        self.elapsed.get_or_insert(0.0);
        self.held = true;
    }

    pub fn release(&mut self) {
        self.held = false;
    }

    pub fn cancel(&mut self) {
        self.held = false;
        self.elapsed = None;
    }

    pub fn active(&self) -> bool {
        self.elapsed.is_some()
    }

    pub fn tick(&mut self, dt: f32) {
        let Some(elapsed) = self.elapsed else { return };
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let elapsed = elapsed + dt;
        self.elapsed = if self.held {
            Some(elapsed % PERIOD)
        } else if elapsed < PERIOD {
            Some(elapsed)
        } else {
            None
        };
    }

    pub fn frame(&self) -> Option<Frame> {
        self.elapsed
            .map(|elapsed| FRAMES[((elapsed / PERIOD * STEPS as f32) as usize).min(STEPS - 1)])
    }
}

/// Original RGBA colours; the renderer premultiplies them when blending.
pub(crate) fn hand_pixel(frame: u8, x: usize, y: usize) -> [u8; 4] {
    let frame = usize::from(frame).min(HAND_FRAMES - 1);
    let offset = ((frame * HAND_SIZE + y) * HAND_SIZE + x) * 4;
    HAND[offset..offset + 4].try_into().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_click_finishes_one_stroke_and_restores_the_pet() {
        let mut animation = Animation::default();
        animation.start();
        animation.release();
        let mut pressed = false;
        for _ in 0..40 {
            pressed |= animation.frame().is_some_and(|frame| frame.squash == 1);
            animation.tick(0.02);
        }
        assert!(pressed);
        assert_eq!(animation.frame(), None);
        assert!(!animation.active());
    }

    #[test]
    fn holding_repeats_and_cancellation_removes_the_hand() {
        let mut animation = Animation::default();
        animation.start();
        let mut contacts = 0;
        let mut was_pressed = false;
        for _ in 0..150 {
            let pressed = animation.frame().unwrap().squash > 0;
            if pressed && !was_pressed {
                contacts += 1;
            }
            was_pressed = pressed;
            animation.tick(0.02);
        }
        assert!(contacts >= 4);
        animation.cancel();
        animation.tick(0.1);
        assert_eq!(animation.frame(), None);
        animation.start();
        assert_eq!(animation.frame(), Some(FRAMES[0]));
    }

    #[test]
    fn rapid_clicks_reach_contact_instead_of_restarting_the_animation() {
        let mut animation = Animation::default();
        for _ in 0..5 {
            animation.start();
            animation.tick(0.06);
            animation.release();
        }
        assert_eq!(animation.frame().unwrap().squash, 1);
    }
}
