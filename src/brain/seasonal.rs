//! Bridge between screen-local seasonal scenes and the real pet's physics.
use super::{acts::Act, Air, Brain, Gait, Goal, State};
use crate::seasonal::{Pet, PetAction, PetRequest};
use crate::sprites::{Bubble, Glyph, PAD_TOP, PAD_X};

impl Brain {
    pub(super) fn on_seasonal_ride(&self) -> bool {
        matches!(
            self.act,
            Some(Act::Seasonal(
                PetAction::Swing | PetAction::Slide | PetAction::SnowRide
            ))
        ) && self.state == State::Act
    }

    pub fn seasonal_pet(&self) -> Pet {
        let busy = self.senses.dsh_working
            || self.senses.typing
            || self.music
            || self.pat.active()
            || self.wall != 0;
        let participating = self.seasonal_jump
            || self.on_seasonal_ride()
            || matches!(self.act, Some(Act::Seasonal(_)))
            || matches!(self.goal, Goal::Seasonal(_));
        Pet {
            x: self.x + self.width * 0.5,
            y: self.y + self.height,
            width: self.width,
            height: self.height,
            facing: self.facing,
            available: !busy && self.state != State::Held && (self.calm() || participating),
            grounded: !matches!(self.state, State::Held | State::Fall) && self.wall == 0,
            on_ledge: self.support.is_some(),
        }
    }

    /// Apply a scene's intention without interrupting dragging, typing, dancing
    /// or sleep. Walking and jumps use the pet's ordinary collision simulation.
    pub fn request_seasonal(&mut self, request: Option<PetRequest>) {
        let Some(request) = request else {
            self.cancel_seasonal();
            return;
        };
        if !request.x.is_finite() || !request.y.is_finite() || !self.seasonal_pet().available {
            return;
        }
        // A cleaner catches the body where it actually stands; it never asks
        // the pet to walk into the moving ball or teleports him off a ledge.
        if request.action == PetAction::SnowRide {
            if self.support.is_some() || !self.seasonal_pet().grounded {
                return;
            }
            if !self.on_seasonal_ride()
                && ((request.x - self.seasonal_pet().x).abs() > self.width * 0.75
                    || (request.y - self.seasonal_pet().y).abs() > 24.0)
            {
                return;
            }
            if self.act != Some(Act::Seasonal(PetAction::SnowRide)) {
                self.seasonal_arrive(PetAction::SnowRide);
            }
            let (left, right) = self.lane();
            self.x = (request.x - self.width * 0.5).clamp(left, right);
            self.y = (request.y - self.height).clamp(self.bounds.top, self.floor_y());
            self.facing = 1;
            self.state_left = 2.0;
            self.seasonal_request = Some(request);
            self.refresh();
            return;
        }
        let previous = self.seasonal_request;
        self.seasonal_request = Some(request);
        if self.state == State::Fall || self.act == Some(Act::Crouch) {
            return;
        }
        if self.on_seasonal_ride() {
            if previous.is_some_and(|old| old.action == request.action) {
                let (left, right) = self.lane();
                self.x = (request.x - self.width * 0.5).clamp(left, right);
                self.y = (request.y - self.height).clamp(self.bounds.top, self.floor_y());
                self.state_left = 2.0;
                self.refresh();
                return;
            }
            if self.act == Some(Act::Seasonal(PetAction::SnowRide))
                && request.action == PetAction::SnowEscape
            {
                self.act = None;
                self.y = self.floor_y();
                self.seasonal_request = Some(request);
                self.seasonal_arrive(PetAction::SnowEscape);
                return;
            }
            self.cancel_seasonal();
            self.seasonal_request = Some(request);
            if self.state == State::Fall {
                return;
            }
        }
        let (left, right) = self.lane();
        let target = (request.x - self.width * 0.5).clamp(left, right);
        let distance = (target - self.x).abs();
        if self.support.is_some() && request.y > self.y + self.height + 12.0 {
            self.seasonal_jump = true;
            self.hop_down(if target >= self.x { 1 } else { -1 });
            return;
        }
        // Only seats may support the pet above his present physical surface.
        if !matches!(request.action, PetAction::Swing | PetAction::Slide)
            && (request.y - self.y - self.height).abs() > 30.0
        {
            return;
        }
        let reach = if matches!(request.action, PetAction::Jump | PetAction::Cheer) {
            self.width * 0.5 + 18.0
        } else {
            (self.width * 0.18).clamp(6.0, 14.0)
        };
        if distance > reach {
            if !matches!(self.goal, Goal::Seasonal(_)) || self.state != State::Walk {
                if !self.calm() && !matches!(self.act, Some(Act::Seasonal(_))) {
                    return;
                }
                self.state = State::Walk;
                self.act = None;
                self.queue = [None; 3];
                self.gait = Gait::Walk;
                self.paused = false;
            }
            self.goal = Goal::Seasonal(request.action);
            self.target_x = Some(target);
            self.facing = if target >= self.x { 1 } else { -1 };
            self.state_left = 20.0;
            return;
        }
        if matches!(self.act, Some(Act::Seasonal(action)) if action == request.action) {
            return;
        }
        let can_start = request.action != PetAction::Jump
            || self.seasonal_cooldown <= 0.0
            || previous.is_none_or(|old| old.action != PetAction::Jump);
        if can_start {
            self.seasonal_arrive(request.action);
        }
    }

    pub fn cancel_seasonal(&mut self) {
        self.seasonal_request = None;
        if self.on_seasonal_ride() {
            self.act = None;
            self.drop_off(false);
        } else if matches!(
            self.act,
            Some(Act::Seasonal(
                PetAction::SnowEscape | PetAction::Tribute | PetAction::SkyWatch | PetAction::Royal
            ))
        ) {
            self.idle(0.4, 0.8);
        } else if matches!(self.goal, Goal::Seasonal(_)) {
            self.idle(0.3, 0.6);
        }
        if self.state != State::Fall && self.act != Some(Act::Crouch) {
            self.seasonal_jump = false;
        }
        self.refresh();
    }

    pub(super) fn seasonal_arrive(&mut self, action: PetAction) {
        self.goal = Goal::None;
        self.target_x = None;
        self.queue = [None; 3];
        if action == PetAction::Jump {
            self.seasonal_jump = true;
            self.pending = Air::Jump;
            self.pending_vx = 0.0;
            self.seasonal_cooldown = 2.0;
            self.begin(Act::Crouch);
        } else {
            self.begin(Act::Seasonal(action));
            self.seasonal_cooldown = 1.45;
            if matches!(
                action,
                PetAction::Cheer | PetAction::Splash | PetAction::Swing | PetAction::Slide
            ) {
                self.care(0.035);
                self.say(Bubble::Yay, 1.0);
            }
        }
        self.refresh();
    }

    pub(super) fn tick_seasonal(&mut self, dt: f32) {
        self.seasonal_cooldown = (self.seasonal_cooldown - dt).max(0.0);
        if self.senses.dsh_working || self.senses.typing || self.music || self.pat.active() {
            self.cancel_seasonal();
        }
        if self.seasonal_jump && self.state != State::Fall && self.act != Some(Act::Crouch) {
            self.seasonal_jump = false;
        }
    }

    pub(super) fn seasonal_reaction(&mut self, action: PetAction, dt: f32) {
        if matches!(action, PetAction::Cheer | PetAction::Splash) && self.every(0.3, dt, true) {
            self.spawn(
                Glyph::Heart,
                PAD_X as f32 + 8.0,
                PAD_TOP as f32 - 2.0,
                0.0,
                -5.0,
                0.75,
            );
        }
        if matches!(
            action,
            PetAction::Gather | PetAction::Roll | PetAction::Build
        ) && self.every(0.35, dt, true)
        {
            self.spawn(
                Glyph::Puff,
                PAD_X as f32 + 13.0,
                self.feet_row(),
                4.0,
                -2.0,
                0.3,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::{Bounds, Senses};
    fn pet() -> Brain {
        Brain::new(
            Bounds {
                left: 0.0,
                right: 900.0,
                top: 0.0,
                floor: 600.0,
            },
            6.0,
            22,
        )
    }
    #[test]
    fn cleaner_ride_moves_the_real_body_and_hands_off_to_recovery() {
        let mut brain = pet();
        brain.idle(10.0, 10.0);
        let senses = Senses {
            hour: 12,
            ..Senses::default()
        };
        let start = brain.seasonal_pet();
        brain.request_seasonal(Some(PetRequest::at(start.x, start.y, PetAction::SnowRide)));
        assert!(brain.on_seasonal_ride());
        assert_ne!(brain.view().snowball, 0);
        for i in 0..60 {
            brain.tick(0.05, &senses);
            brain.request_seasonal(Some(PetRequest::at(
                start.x + i as f32 * 2.0,
                start.y,
                PetAction::SnowRide,
            )));
        }
        assert!((brain.seasonal_pet().x - start.x - 118.0).abs() < 0.1);
        let now = brain.seasonal_pet();
        brain.request_seasonal(Some(PetRequest::at(now.x, now.y, PetAction::SnowEscape)));
        assert_eq!(brain.act, Some(Act::Seasonal(PetAction::SnowEscape)));
        assert!(!brain.on_seasonal_ride());
        assert_eq!(brain.view().snowball, 0);
        assert!(brain.seasonal_pet().grounded);
        brain.cancel_seasonal();
        assert_eq!(brain.state, State::Idle);
    }

    #[test]
    fn low_window_support_is_exposed_and_cannot_board_a_snowball() {
        let mut brain = pet();
        brain.idle(10.0, 10.0);
        let ledge = crate::brain::Ledge {
            left: 0.0,
            right: 900.0,
            y: 590.0,
        };
        brain.set_ledges(&[ledge]);
        brain.y = ledge.y - brain.height;
        brain.support = Some(ledge);
        let pet = brain.seasonal_pet();
        assert!(pet.grounded && pet.on_ledge && pet.available);
        let before = brain.position();
        brain.request_seasonal(Some(PetRequest::at(pet.x, pet.y, PetAction::SnowRide)));
        assert_eq!(brain.position(), before);
        assert!(!brain.on_seasonal_ride());
        assert_eq!(brain.view().snowball, 0);
    }

    #[test]
    fn grabbing_and_work_interrupt_snow_and_crown_without_stale_costumes() {
        for action in [PetAction::SnowRide, PetAction::Royal, PetAction::Tribute] {
            let mut brain = pet();
            brain.idle(10.0, 10.0);
            let pet = brain.seasonal_pet();
            brain.request_seasonal(Some(PetRequest::at(pet.x, pet.y, action)));
            brain.grab();
            let position = brain.position();
            brain.request_seasonal(Some(PetRequest::at(100.0, 600.0, action)));
            assert_eq!(brain.position(), position);
            assert_eq!(brain.state, State::Held);
            assert_eq!(brain.view().snowball, 0);
            assert!(!brain.view().leaf_crown);

            let mut brain = self::pet();
            brain.idle(10.0, 10.0);
            let pet = brain.seasonal_pet();
            brain.request_seasonal(Some(PetRequest::at(pet.x, pet.y, action)));
            brain.tick(
                0.05,
                &Senses {
                    hour: 12,
                    dsh_working: true,
                    ..Senses::default()
                },
            );
            assert_eq!(brain.act, Some(Act::Laptop));
            assert_eq!(brain.view().snowball, 0);
            assert!(!brain.view().leaf_crown);
        }
    }

    #[test]
    fn seasonal_walk_and_jump_use_the_real_body_and_gravity() {
        let mut brain = pet();
        brain.idle(1.0, 1.0);
        let request = PetRequest::at(650.0, 600.0, PetAction::Gather);
        let senses = Senses {
            hour: 12,
            ..Senses::default()
        };
        for _ in 0..600 {
            brain.tick(0.02, &senses);
            brain.request_seasonal(Some(request));
        }
        assert!((brain.seasonal_pet().x - 650.0).abs() < 25.0);
        brain.seasonal_cooldown = 0.0;
        brain.request_seasonal(Some(PetRequest::at(650.0, 600.0, PetAction::Jump)));
        let mut airborne = false;
        for _ in 0..100 {
            brain.tick(0.02, &senses);
            airborne |= !brain.seasonal_pet().grounded;
        }
        assert!(airborne);
        assert!((brain.seasonal_pet().y - 600.0).abs() < 1.0);
    }
    #[test]
    fn seasonal_jump_stays_over_the_pile_and_landing_can_immediately_cheer() {
        let mut brain = pet();
        brain.idle(1.0, 1.0);
        let senses = Senses {
            hour: 12,
            ..Senses::default()
        };
        brain.facing = 1;
        let x = brain.seasonal_pet().x;
        brain.request_seasonal(Some(PetRequest::at(x, 600.0, PetAction::Gather)));
        brain.request_seasonal(Some(PetRequest::at(x, 600.0, PetAction::Jump)));
        let mut airborne = false;
        for _ in 0..100 {
            brain.tick(0.02, &senses);
            airborne |= !brain.seasonal_pet().grounded;
            if airborne && brain.seasonal_pet().grounded {
                break;
            }
        }
        assert!(airborne);
        assert!((brain.seasonal_pet().x - x).abs() < 1.0);
        brain.request_seasonal(Some(PetRequest::at(x, 600.0, PetAction::Cheer)));
        assert_eq!(brain.act, Some(Act::Seasonal(PetAction::Cheer)));
    }

    #[test]
    fn seasonal_requests_preserve_dragging_and_dsh_work() {
        let mut brain = pet();
        brain.grab();
        let position = brain.position();
        brain.request_seasonal(Some(PetRequest::at(50.0, 600.0, PetAction::Slide)));
        assert_eq!(brain.state, State::Held);
        assert_eq!(brain.position(), position);
        brain.release();
        let senses = Senses {
            dsh_working: true,
            hour: 12,
            ..Senses::default()
        };
        for _ in 0..100 {
            brain.tick(0.02, &senses);
        }
        brain.request_seasonal(Some(PetRequest::at(50.0, 600.0, PetAction::Gather)));
        assert_eq!(brain.act, Some(Act::Laptop));
    }
}
