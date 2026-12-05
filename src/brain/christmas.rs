//! Local Christmas targets and the pet's visits to the scene.
//!
//! The Windows scene owns decoration windows and their physical state.  Brain
//! only receives a snapshot of decorations on the pet's current monitor and
//! emits semantic events for the scene to apply.

use super::acts::{Act, OPEN_AT};
use super::notice::AWAY_AFTER;
use super::{Brain, Gait, Goal, State, WALK_SPEED};
use crate::christmas::{ChristmasAction, ChristmasEvent, ChristmasTarget, DecorationId, TreeTask};
use crate::sprites::{Bubble, PropKind};

const TREE_ORNAMENT_AT: [f32; 3] = [1.3, 2.5, 3.7];

impl Brain {
    /// The explicit Christmas setting, independent of both the date and hat setting.
    pub fn christmas(&self) -> bool {
        self.christmas
    }

    /// Dress up, but let the scene provide the actual local decorations.
    pub fn set_christmas(&mut self, on: bool) {
        if self.christmas == on {
            return;
        }
        self.christmas = on;
        self.christmas_wait = if on { 0.8 } else { 0.0 };
        self.christmas_next = 0;
        self.christmas_action = None;
        self.christmas_events.clear();
        if !on {
            self.christmas_targets.clear();
        }
        self.sync_christmas();
        self.refresh();
    }

    /// Replace the local scene snapshot supplied by the platform scene.
    /// Stable ids make duplicate trees, snowmen, and presents unambiguous.
    pub fn set_christmas_targets(&mut self, targets: &[ChristmasTarget]) {
        let active = self.visit_id();
        let moved = active.is_some_and(|id| {
            let old = self.christmas_targets.iter().find(|target| target.id == id);
            let new = targets.iter().find(|target| target.id == id);
            match (old, new) {
                (Some(old), Some(new)) => {
                    old.id != new.id
                        || old.kind != new.kind
                        || old.x != new.x
                        || (old.y - new.y).abs() > self.unit.max(1.0)
                        || old.width != new.width
                        || old.height != new.height
                }
                (Some(_), None) => true,
                (None, _) => false,
            }
        });
        self.christmas_targets.clear();
        self.christmas_targets.extend_from_slice(targets);
        if moved {
            self.cancel_christmas_visit();
        }
        self.sync_christmas();
        self.refresh();
    }

    /// Take one semantic event for the scene, preserving event order.
    pub fn take_christmas_event(&mut self) -> Option<ChristmasEvent> {
        if self.christmas_events.is_empty() {
            None
        } else {
            Some(self.christmas_events.remove(0))
        }
    }

    /// The saved ordinary hat remains untouched while Christmas supplies its own.
    pub(super) fn wears_hat(&self) -> bool {
        self.hat || self.christmas
    }

    fn target(&self, id: DecorationId) -> Option<ChristmasTarget> {
        self.christmas_targets
            .iter()
            .copied()
            .find(|target| target.id == id && self.christmas_target_reachable(*target))
    }

    /// A visit walks along the current floor or ledge; it cannot reach an item
    /// on a different vertical level merely by lining up with its x coordinate.
    fn christmas_target_reachable(&self, target: ChristmasTarget) -> bool {
        if ![target.x, target.y, target.width, target.height]
            .iter()
            .all(|value| value.is_finite())
            || target.width <= 0.0
            || target.height <= 0.0
        {
            return false;
        }
        let reach = 2.0 * self.unit;
        let feet = if self.support.is_none() {
            self.snow_profile
                .as_ref()
                .and_then(|profile| profile.surface_at(target.x + target.width * 0.5))
                .map(|surface| surface.max(self.bounds.top + self.height))
                .unwrap_or(self.ground_y() + self.height)
        } else {
            self.ground_y() + self.height
        };
        let head = feet - self.height;
        let (left, right) = self.lane();
        target.y + target.height >= head - reach
            && target.y <= feet + reach
            && target.x + target.width >= left - reach
            && target.x <= right + self.width + reach
    }

    fn visit_id(&self) -> Option<DecorationId> {
        match self.act {
            Some(Act::Christmas(id)) => Some(id),
            _ => match self.goal {
                Goal::Christmas(id) => Some(id),
                _ => None,
            },
        }
    }

    fn cancel_christmas_visit(&mut self) {
        if let Some(id) = self.visit_id() {
            self.christmas_events.retain(|event| event.id != id);
        }
        self.christmas_action = None;
        self.goal = Goal::None;
        self.target_x = None;
        self.queue = [None; 3];
        if !matches!(self.state, State::Held | State::Fall) {
            self.state = State::Idle;
            self.act = None;
            self.state_left = 0.4;
        }
    }

    fn next_tree_task(tree: crate::sprites::TreeDecor) -> Option<TreeTask> {
        if tree.ornaments < 6 {
            Some(TreeTask::Ornaments)
        } else if !tree.garland {
            Some(TreeTask::Garland)
        } else if !tree.topper {
            Some(TreeTask::Topper)
        } else if tree.lights < 3 {
            Some(TreeTask::Lights)
        } else {
            None
        }
    }

    fn action_for(target: ChristmasTarget) -> ChristmasAction {
        match target.kind {
            PropKind::ChristmasTree => Self::next_tree_task(target.tree)
                .map(ChristmasAction::Decorate)
                .unwrap_or(ChristmasAction::Move),
            PropKind::ChristmasPresents if !target.present_open => ChristmasAction::OpenPresent,
            PropKind::Snowman | PropKind::CandyCane => ChristmasAction::Greet,
            _ => ChristmasAction::Move,
        }
    }

    fn queue_christmas_event(&mut self, id: DecorationId, action: ChristmasAction) {
        if self.christmas_events.len() < 16 {
            self.christmas_events.push(ChristmasEvent { id, action });
        }
    }

    pub(super) fn christmas_target_action(&self, id: DecorationId) -> Option<ChristmasAction> {
        self.target(id).map(Self::action_for)
    }

    fn tree_is_incomplete(&self, target: ChristmasTarget) -> bool {
        self.christmas_target_reachable(target)
            && target.kind == PropKind::ChristmasTree
            && Self::next_tree_task(target.tree).is_some()
    }

    pub(super) fn has_incomplete_tree_target(&self) -> bool {
        self.christmas
            && self
                .christmas_targets
                .iter()
                .copied()
                .any(|target| self.tree_is_incomplete(target))
    }

    pub(super) fn seek_christmas_priority(&mut self) -> bool {
        (self.has_santa_gift_target() || self.has_incomplete_tree_target()) && self.seek_christmas()
    }

    fn has_santa_gift_target(&self) -> bool {
        self.christmas
            && self
                .christmas_targets
                .iter()
                .copied()
                .any(|target| target.santa_gift && self.christmas_target_reachable(target))
    }

    /// Cancel an active visit when its shared-scene target disappears or moves.
    pub(super) fn sync_christmas(&mut self) {
        if let Some(id) = self.visit_id() {
            if self.target(id).is_none() {
                self.cancel_christmas_visit();
            }
        }
    }

    pub(super) fn tick_christmas(&mut self, dt: f32) {
        if !self.christmas {
            return;
        }
        self.christmas_wait = (self.christmas_wait - dt).max(0.0);
        self.sync_christmas();
    }

    /// Called only when an idle interval ends, never to interrupt an action.
    pub(super) fn seek_christmas(&mut self) -> bool {
        if !self.christmas
            || self.christmas_wait > 0.0
            || self.state != State::Idle
            || self.pat.active()
            || self.music
            || self.senses.dsh_working
            || self.senses.typing
            || self.senses.battery_low
            || self.senses.idle_seconds > AWAY_AFTER
            || self.wall != 0
            || self.queue.iter().any(Option::is_some)
        {
            return false;
        }
        let santa_gift = self
            .christmas_targets
            .iter()
            .copied()
            .filter(|target| target.santa_gift && self.christmas_target_reachable(*target))
            .max_by_key(|target| target.id);
        let incomplete_tree = self
            .christmas_targets
            .iter()
            .copied()
            .find(|target| self.tree_is_incomplete(*target));
        let target = santa_gift.or(incomplete_tree).or_else(|| {
            self.christmas_targets
                .iter()
                .copied()
                .filter(|target| {
                    self.christmas_target_reachable(*target) && target.id >= self.christmas_next
                })
                .min_by_key(|target| target.id)
                .or_else(|| {
                    self.christmas_targets
                        .iter()
                        .copied()
                        .filter(|target| self.christmas_target_reachable(*target))
                        .min_by_key(|target| target.id)
                })
        });
        let Some(target) = target else {
            return false;
        };
        let action = Self::action_for(target);
        self.christmas_next = target.id.wrapping_add(1);
        self.christmas_action = Some(action);
        self.christmas_wait = match action {
            ChristmasAction::Decorate(_) => self.rng.range(0.8, 1.5),
            ChristmasAction::Move if target.kind == PropKind::ChristmasPresents => {
                self.rng.range(5.0, 10.0)
            }
            ChristmasAction::Move => self.rng.range(8.0, 14.0),
            ChristmasAction::Greet | ChristmasAction::OpenPresent => self.rng.range(5.0, 10.0),
        };
        self.state = State::Walk;
        self.act = None;
        self.goal = Goal::Christmas(target.id);
        self.gait = Gait::Walk;
        self.target_x = None;
        self.paused = false;
        self.state_left = (self.bounds.right - self.bounds.left) / (WALK_SPEED * self.k) + 2.0;
        self.steer_christmas(target.id);
        if self
            .target_x
            .is_some_and(|spot| (spot - self.x).abs() < self.unit * 0.2)
        {
            self.arrive();
        }
        true
    }

    pub(super) fn steer_christmas(&mut self, id: DecorationId) {
        let Some(target) = self.target(id) else {
            self.cancel_christmas_visit();
            return;
        };
        let from_left = self.x + self.width / 2.0 <= target.x + target.width / 2.0;
        let beside = if from_left {
            target.x - self.width + 2.0 * self.unit
        } else {
            target.x + target.width - 2.0 * self.unit
        };
        let (low, high) = self.lane();
        let spot = beside.max(low).min(high);
        if self.target_x != Some(spot) {
            self.target_x = Some(spot);
            self.facing = if spot >= self.x { 1 } else { -1 };
        }
    }

    pub(super) fn reach_christmas(&mut self, id: DecorationId) {
        if self.christmas && self.target(id).is_some() {
            self.begin(Act::Christmas(id));
        } else {
            self.cancel_christmas_visit();
        }
    }

    pub(super) fn christmas_started(&mut self, id: DecorationId) {
        let Some(target) = self.target(id) else {
            self.state_left = 0.0;
            return;
        };
        // The scene may change while the pet walks over (for example, the user
        // opens a present). Choose from the current snapshot on arrival, then
        // keep that action stable while its animation produces events.
        let action = Self::action_for(target);
        self.christmas_action = Some(action);
        self.face_christmas(target);
        if matches!(action, ChristmasAction::Greet | ChristmasAction::Move) {
            if action == ChristmasAction::Greet {
                self.queue_christmas_event(id, action);
            }
            match target.kind {
                PropKind::Snowman => self.say(Bubble::Hi, 1.8),
                PropKind::CandyCane => self.say(Bubble::Yum, 1.8),
                _ => self.say(Bubble::Yay, 1.8),
            }
        }
    }

    fn face_christmas(&mut self, target: ChristmasTarget) {
        let centre = target.x + target.width * 0.5;
        self.facing = if centre >= self.x + self.width * 0.5 {
            1
        } else {
            -1
        };
    }

    pub(super) fn christmas_reaction(&mut self, id: DecorationId, dt: f32) {
        let Some(target) = self.target(id) else {
            self.state_left = 0.0;
            return;
        };
        let action = self
            .christmas_action
            .unwrap_or_else(|| Self::action_for(target));
        match action {
            ChristmasAction::Greet => {}
            ChristmasAction::Move if self.passed(1.2, dt) => {
                self.queue_christmas_event(id, ChristmasAction::Move);
                self.say(Bubble::Yay, 1.2);
            }
            ChristmasAction::Move => {}
            ChristmasAction::OpenPresent if self.passed(OPEN_AT, dt) => {
                self.queue_christmas_event(id, ChristmasAction::OpenPresent);
                self.say(Bubble::Yay, 1.8);
                self.care(0.08);
            }
            ChristmasAction::Decorate(task) => match task {
                TreeTask::Ornaments => {
                    for &moment in &TREE_ORNAMENT_AT {
                        if self.passed(moment, dt) {
                            self.queue_christmas_event(id, ChristmasAction::Decorate(task));
                        }
                    }
                }
                _ if self.passed(1.2, dt) => {
                    self.queue_christmas_event(id, ChristmasAction::Decorate(task));
                    if task == TreeTask::Palette {
                        self.say(Bubble::Yay, 1.0);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    pub(super) fn finish_christmas(&mut self, id: DecorationId) {
        let action = self.christmas_action;
        if action == Some(ChristmasAction::Greet) {
            self.queue_christmas_event(id, ChristmasAction::Move);
        }
        if let Some(target) = self.target(id) {
            self.christmas_wait = if self.tree_is_incomplete(target) {
                self.rng.range(0.5, 1.2)
            } else if action == Some(ChristmasAction::Move)
                && target.kind != PropKind::ChristmasPresents
            {
                self.rng.range(8.0, 14.0)
            } else {
                self.rng.range(5.0, 10.0)
            };
        }
        self.christmas_action = None;
        self.idle(0.5, 2.5);
    }
}
