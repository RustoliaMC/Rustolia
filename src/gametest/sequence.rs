use std::{cell::Cell, collections::VecDeque, rc::Rc};

use super::{GameTestException, GameTestHelper, TestResult, messages::translated};

pub type TestAction = Box<dyn FnMut(&mut GameTestHelper<'_>) -> TestResult>;

enum EventAction {
    Wait(TestAction),
    Execute(TestAction),
    After(i32, TestAction),
    For(i32, TestAction),
}

pub struct GameTestEvent {
    pub expected_delay: Option<i64>,
    pub minimum_delay: Option<i64>,
    action: EventAction,
}

impl GameTestEvent {
    pub fn create(action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static) -> Self {
        Self {
            expected_delay: None,
            minimum_delay: None,
            action: EventAction::Wait(Box::new(action)),
        }
    }

    pub fn with_expected_delay(
        delay: i64,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) -> Self {
        Self {
            expected_delay: Some(delay),
            ..Self::create(action)
        }
    }

    pub fn with_minimum_delay(
        delay: i64,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) -> Self {
        Self {
            minimum_delay: Some(delay),
            ..Self::create(action)
        }
    }
}

pub struct GameTestSequence {
    events: VecDeque<GameTestEvent>,
    last_tick: i32,
}

impl GameTestSequence {
    pub fn new(current_tick: i32) -> Self {
        Self {
            events: VecDeque::new(),
            last_tick: current_tick,
        }
    }

    pub fn push(&mut self, event: GameTestEvent) -> &mut Self {
        self.events.push_back(event);
        self
    }

    pub fn then_wait_until(
        &mut self,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) -> &mut Self {
        self.push(GameTestEvent::create(action))
    }
    pub fn then_wait_until_tick(
        &mut self,
        delay: i64,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) -> &mut Self {
        self.push(GameTestEvent::with_expected_delay(delay, action))
    }
    pub fn then_wait_at_least(
        &mut self,
        delay: i64,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) -> &mut Self {
        self.push(GameTestEvent::with_minimum_delay(delay, action))
    }
    pub fn then_idle(&mut self, ticks: i32) -> &mut Self {
        self.then_execute_after(ticks, |_| Ok(()))
    }

    fn push_action(&mut self, action: EventAction) -> &mut Self {
        self.push(GameTestEvent {
            expected_delay: None,
            minimum_delay: None,
            action,
        })
    }
    pub fn then_execute(
        &mut self,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) -> &mut Self {
        self.push_action(EventAction::Execute(Box::new(action)))
    }
    pub fn then_execute_after(
        &mut self,
        ticks: i32,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) -> &mut Self {
        self.push_action(EventAction::After(ticks, Box::new(action)))
    }
    pub fn then_execute_for(
        &mut self,
        ticks: i32,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) -> &mut Self {
        self.push_action(EventAction::For(ticks, Box::new(action)))
    }
    pub fn then_succeed(&mut self) {
        self.then_wait_until(|helper| {
            helper.succeed();
            Ok(())
        });
    }
    pub fn then_fail(
        &mut self,
        mut error: impl FnMut(&GameTestHelper<'_>) -> GameTestException + 'static,
    ) {
        self.then_wait_until(move |helper| {
            let error = error(helper);
            helper.record_failure(error);
            Ok(())
        });
    }
    pub fn then_trigger(&mut self) -> SequenceCondition {
        let condition = SequenceCondition::default();
        let trigger = condition.clone();
        self.then_wait_until(move |helper| trigger.trigger(helper.tick()));
        condition
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn tick_and_continue(&mut self, helper: &mut GameTestHelper<'_>) {
        self.tick(helper, false);
    }
    pub fn tick_and_fail_if_not_complete(&mut self, helper: &mut GameTestHelper<'_>) {
        self.tick(helper, true);
    }

    fn tick(&mut self, helper: &mut GameTestHelper<'_>, final_tick: bool) {
        let tick = helper.tick();
        while let Some(event) = self.events.front_mut() {
            let elapsed = tick.wrapping_sub(self.last_tick);
            let waiting = || {
                GameTestException::assertion(
                    translated("test.error.sequence.not_completed", vec![]),
                    tick,
                )
            };
            let result = match &mut event.action {
                EventAction::Wait(action) => action(helper),
                EventAction::Execute(action) => execute(helper, action),
                EventAction::After(delay, _) if elapsed < *delay => Err(waiting()),
                EventAction::After(_, action) => execute(helper, action),
                EventAction::For(delay, action) if elapsed < *delay => {
                    execute(helper, action).and_then(|_| Err(waiting()))
                }
                EventAction::For(_, _) => Ok(()),
            };
            if let Err(error) = result {
                if final_tick || !error.is_assertion() {
                    helper.record_failure(error);
                }
                return;
            }
            let previous_tick = std::mem::replace(&mut self.last_tick, tick);
            let event = self.events.pop_front().unwrap();
            let mismatch = event
                .minimum_delay
                .filter(|delay| *delay > i64::from(elapsed))
                .map(|delay| ("test.error.sequence.minimum_tick", delay))
                .or_else(|| {
                    event
                        .expected_delay
                        .filter(|delay| *delay != i64::from(elapsed))
                        .map(|delay| ("test.error.sequence.invalid_tick", delay))
                });
            if let Some((key, delay)) = mismatch {
                helper.record_failure(GameTestException::assertion(
                    translated(
                        key,
                        vec![(i64::from(previous_tick).wrapping_add(delay)).into()],
                    ),
                    tick,
                ));
                return;
            }
        }
    }
}

fn execute(helper: &mut GameTestHelper<'_>, action: &mut TestAction) -> TestResult {
    match action(helper) {
        Err(error) if error.is_assertion() => {
            helper.record_failure(error);
            Ok(())
        }
        result => result,
    }
}

#[derive(Clone, Default)]
pub struct SequenceCondition(Rc<Cell<Option<i32>>>);

impl SequenceCondition {
    pub fn trigger(&self, tick: i32) -> TestResult {
        if let Some(previous) = self.0.get() {
            return Err(GameTestException::unknown(format!(
                "Condition already triggered at {previous}"
            )));
        }
        self.0.set(Some(tick));
        Ok(())
    }

    pub fn assert_triggered_this_tick(&self, tick: i32) -> TestResult {
        match self.0.get() {
            Some(previous) if previous == tick => Ok(()),
            Some(previous) => Err(GameTestException::assertion(
                translated(
                    "test.error.sequence.condition_already_triggered",
                    vec![i64::from(previous).into()],
                ),
                tick,
            )),
            None => Err(GameTestException::assertion(
                translated("test.error.sequence.condition_not_triggered", vec![]),
                tick,
            )),
        }
    }
}
