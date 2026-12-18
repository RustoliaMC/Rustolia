//! Stateful prompt graphs for the legacy Bukkit conversation API.
//! Hosts route input to the active conversation and poll cancellation deadlines.
use std::any::Any;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

pub trait Conversable {
    fn send_raw_message(&mut self, message: &str);
    fn send_raw_message_from(&mut self, _: Option<[u8; 16]>, message: &str) {
        self.send_raw_message(message);
    }
    fn is_player(&self) -> bool {
        false
    }
    fn is_conversing(&self) -> bool {
        false
    }
    /// Returns whether the participant accepted this conversation.
    fn begin_conversation(&mut self, _: bool) -> bool {
        true
    }
    fn abandon_conversation(&mut self, _: &ConversationAbandonedEvent) {}
    fn find_player(&self, _: &str) -> Option<String> {
        None
    }
}

pub type SessionData = BTreeMap<String, Arc<dyn Any + Send + Sync>>;
pub struct ConversationContext {
    plugin: Option<String>,
    participant: Box<dyn Conversable>,
    session: SessionData,
}
impl ConversationContext {
    pub fn plugin(&self) -> Option<&str> {
        self.plugin.as_deref()
    }
    pub fn for_whom(&self) -> &dyn Conversable {
        self.participant.as_ref()
    }
    pub fn for_whom_mut(&mut self) -> &mut dyn Conversable {
        self.participant.as_mut()
    }
    pub fn all_session_data(&self) -> &SessionData {
        &self.session
    }
    pub fn get_session_data<T: 'static>(&self, key: &str) -> Option<&T> {
        self.session.get(key)?.downcast_ref()
    }
    pub fn set_session_data(&mut self, key: impl Into<String>, value: impl Any + Send + Sync) {
        self.session.insert(key.into(), Arc::new(value));
    }
    pub fn remove_session_data(&mut self, key: &str) {
        self.session.remove(key);
    }
}

pub trait ConversationPrefix {
    fn prefix(&self, context: &ConversationContext) -> String;
}
impl<F: Fn(&ConversationContext) -> String> ConversationPrefix for F {
    fn prefix(&self, context: &ConversationContext) -> String {
        self(context)
    }
}
pub struct NullConversationPrefix;
impl ConversationPrefix for NullConversationPrefix {
    fn prefix(&self, _: &ConversationContext) -> String {
        String::new()
    }
}
pub struct PluginNameConversationPrefix(String);
impl PluginNameConversationPrefix {
    pub fn new(plugin: &str) -> Self {
        Self::with_style(plugin, " > ", "§d")
    }
    pub fn with_style(plugin: &str, separator: &str, color: &str) -> Self {
        Self(format!("{color}{plugin}{separator}§f"))
    }
}
impl ConversationPrefix for PluginNameConversationPrefix {
    fn prefix(&self, _: &ConversationContext) -> String {
        self.0.clone()
    }
}

pub type PromptRef = std::rc::Rc<dyn Prompt>;
pub const END_OF_CONVERSATION: Option<PromptRef> = None;

pub enum PromptTransition {
    Stay,
    Next(PromptRef),
    End,
}
impl From<Option<PromptRef>> for PromptTransition {
    fn from(next: Option<PromptRef>) -> Self {
        next.map_or(Self::End, Self::Next)
    }
}
pub trait Prompt {
    fn prompt_text(&self, context: &ConversationContext) -> String;
    fn blocks_for_input(&self, _: &ConversationContext) -> bool {
        true
    }
    fn accept_input(
        &self,
        context: &mut ConversationContext,
        input: Option<&str>,
    ) -> PromptTransition;
}

pub struct MessagePrompt<F> {
    pub message: String,
    pub next: F,
}
impl<F: Fn(&mut ConversationContext) -> PromptTransition> Prompt for MessagePrompt<F> {
    fn prompt_text(&self, _: &ConversationContext) -> String {
        self.message.clone()
    }
    fn blocks_for_input(&self, _: &ConversationContext) -> bool {
        false
    }
    fn accept_input(&self, context: &mut ConversationContext, _: Option<&str>) -> PromptTransition {
        (self.next)(context)
    }
}

pub struct StringPrompt<F> {
    pub message: String,
    pub accept: F,
}
impl<F: Fn(&mut ConversationContext, Option<&str>) -> PromptTransition> Prompt for StringPrompt<F> {
    fn prompt_text(&self, _: &ConversationContext) -> String {
        self.message.clone()
    }
    fn accept_input(
        &self,
        context: &mut ConversationContext,
        input: Option<&str>,
    ) -> PromptTransition {
        (self.accept)(context, input)
    }
}

/// An adapter for prompts that validate input and re-display on invalid input.
pub trait ValidatingPrompt {
    type Input;
    fn prompt_text(&self, context: &ConversationContext) -> String;
    fn validate(
        &self,
        context: &ConversationContext,
        input: &str,
    ) -> Result<Self::Input, Option<String>>;
    fn accept_validated_input(
        &self,
        context: &mut ConversationContext,
        value: Self::Input,
    ) -> PromptTransition;
}
impl<T: ValidatingPrompt> Prompt for T {
    fn prompt_text(&self, context: &ConversationContext) -> String {
        ValidatingPrompt::prompt_text(self, context)
    }
    fn accept_input(
        &self,
        context: &mut ConversationContext,
        input: Option<&str>,
    ) -> PromptTransition {
        let Some(input) = input else {
            return PromptTransition::Stay;
        };
        match self.validate(context, input) {
            Ok(value) => self.accept_validated_input(context, value),
            Err(message) => {
                if let Some(message) = message {
                    context
                        .for_whom_mut()
                        .send_raw_message(&format!("§c{message}"));
                }
                PromptTransition::Stay
            }
        }
    }
}

pub struct BooleanPrompt<F> {
    pub message: String,
    pub invalid: Option<String>,
    pub accept: F,
}
impl<F> BooleanPrompt<F> {
    pub fn parse(input: &str) -> Option<bool> {
        match input.to_lowercase().as_str() {
            "true" | "on" | "yes" | "y" | "1" | "right" | "correct" | "valid" => Some(true),
            "false" | "off" | "no" | "n" | "0" | "wrong" | "incorrect" | "invalid" => Some(false),
            _ => None,
        }
    }
}
impl<F: Fn(&mut ConversationContext, bool) -> PromptTransition> ValidatingPrompt
    for BooleanPrompt<F>
{
    type Input = bool;
    fn prompt_text(&self, _: &ConversationContext) -> String {
        self.message.clone()
    }
    fn validate(&self, _: &ConversationContext, input: &str) -> Result<bool, Option<String>> {
        Self::parse(input).ok_or_else(|| self.invalid.clone())
    }
    fn accept_validated_input(
        &self,
        context: &mut ConversationContext,
        value: bool,
    ) -> PromptTransition {
        (self.accept)(context, value)
    }
}

pub struct FixedSetPrompt<F> {
    pub message: String,
    pub choices: Vec<String>,
    pub invalid: Option<String>,
    pub accept: F,
}
impl<F> FixedSetPrompt<F> {
    pub fn format_fixed_set(&self) -> String {
        format!("[{}]", self.choices.join(", "))
    }
}
impl<F: Fn(&mut ConversationContext, String) -> PromptTransition> ValidatingPrompt
    for FixedSetPrompt<F>
{
    type Input = String;
    fn prompt_text(&self, _: &ConversationContext) -> String {
        self.message.clone()
    }
    fn validate(&self, _: &ConversationContext, input: &str) -> Result<String, Option<String>> {
        self.choices
            .iter()
            .find(|choice| *choice == input)
            .cloned()
            .ok_or_else(|| self.invalid.clone())
    }
    fn accept_validated_input(
        &self,
        context: &mut ConversationContext,
        value: String,
    ) -> PromptTransition {
        (self.accept)(context, value)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NumericInput {
    Integer(i32),
    Long(i64),
    BigInteger {
        negative: bool,
        radix: u32,
        digits: String,
    },
    Float(f32),
    Double(f64),
    BigDecimal(String),
}
impl NumericInput {
    /// Parses the numeric forms accepted by Commons Lang's NumberUtils.
    pub fn parse(input: &str) -> Option<Self> {
        let unsigned = input.strip_prefix(['+', '-']).unwrap_or(input);
        let negative = input.starts_with('-');
        if let Some(hex) = unsigned
            .strip_prefix("0x")
            .or_else(|| unsigned.strip_prefix("0X"))
        {
            return parse_integer(hex, negative, 16);
        }
        let suffix = input.as_bytes().last().copied()?;
        let suffixed = matches!(suffix, b'f' | b'F' | b'd' | b'D' | b'l' | b'L');
        let number = if suffixed {
            &input[..input.len() - 1]
        } else {
            input
        };
        let unsigned = number.strip_prefix(['+', '-']).unwrap_or(number);
        if unsigned.is_empty() {
            return None;
        }
        if unsigned.starts_with('0')
            && unsigned.len() > 1
            && unsigned.as_bytes()[1].is_ascii_digit()
            && !unsigned.contains('.')
        {
            return (!suffixed)
                .then(|| parse_integer(unsigned, negative, 8))
                .flatten();
        }
        if unsigned.bytes().all(|byte| byte.is_ascii_digit())
            && (!suffixed || matches!(suffix, b'l' | b'L'))
        {
            let parsed = parse_integer(unsigned, negative, 10)?;
            return Some(match parsed {
                Self::Integer(value) if suffixed => Self::Long(i64::from(value)),
                other => other,
            });
        }
        if matches!(suffix, b'l' | b'L')
            || !unsigned
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E'))
        {
            return None;
        }
        let double: f64 = number.parse().ok()?;
        let nonzero = unsigned
            .split(['e', 'E'])
            .next()?
            .bytes()
            .any(|byte| matches!(byte, b'1'..=b'9'));
        let float = double as f32;
        let float_valid = float.is_finite() && (float != 0.0 || !nonzero);
        let double_valid = double.is_finite() && (double != 0.0 || !nonzero);
        if matches!(suffix, b'f' | b'F') && float_valid {
            return Some(Self::Float(float));
        }
        if suffixed && double_valid {
            return Some(Self::Double(double));
        }
        if !suffixed && float_valid && float.to_string() == double.to_string() {
            return Some(Self::Float(float));
        }
        if !suffixed
            && double_valid
            && decimal_signature(number)? == decimal_signature(&double.to_string())?
        {
            return Some(Self::Double(double));
        }
        Some(Self::BigDecimal(number.into()))
    }
    pub fn as_f64(&self) -> f64 {
        match self {
            Self::Integer(value) => f64::from(*value),
            Self::Long(value) => *value as f64,
            Self::Float(value) => f64::from(*value),
            Self::Double(value) => *value,
            Self::BigDecimal(value) => value.parse().unwrap_or(f64::NAN),
            Self::BigInteger {
                negative,
                radix,
                digits,
            } => {
                let value = digits
                    .chars()
                    .filter_map(|digit| digit.to_digit(*radix))
                    .fold(0.0, |value, digit| {
                        value * f64::from(*radix) + f64::from(digit)
                    });
                if *negative { -value } else { value }
            }
        }
    }
}
fn parse_integer(digits: &str, negative: bool, radix: u32) -> Option<NumericInput> {
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let signed = if negative {
        format!("-{digits}")
    } else {
        digits.into()
    };
    Some(match i64::from_str_radix(&signed, radix) {
        Ok(value) => i32::try_from(value).map_or(NumericInput::Long(value), NumericInput::Integer),
        Err(_) => NumericInput::BigInteger {
            negative,
            radix,
            digits: digits.into(),
        },
    })
}
fn decimal_signature(input: &str) -> Option<(bool, String, i64)> {
    let negative = input.starts_with('-');
    let input = input.strip_prefix(['+', '-']).unwrap_or(input);
    let (mantissa, exponent) = input.split_once(['e', 'E']).unwrap_or((input, "0"));
    let (_, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = mantissa.replace('.', "");
    let trimmed = digits.trim_matches('0');
    let trailing = digits.len() - digits.trim_end_matches('0').len();
    let power = exponent
        .parse::<i64>()
        .ok()?
        .checked_sub(fraction.len() as i64)?
        .checked_add(trailing as i64)?;
    if trimmed.is_empty() {
        Some((false, String::new(), 0))
    } else {
        Some((negative, trimmed.into(), power))
    }
}

type NumericValidation = dyn Fn(&ConversationContext, &NumericInput) -> bool;
type NumericFailure = dyn Fn(&ConversationContext, &NumericInput) -> Option<String>;
type NonNumericFailure = dyn Fn(&ConversationContext, &str) -> Option<String>;
pub struct NumericPrompt<F> {
    pub message: String,
    pub is_number_valid: Option<Box<NumericValidation>>,
    pub failed_validation: Option<Box<NumericFailure>>,
    pub input_not_numeric: Option<Box<NonNumericFailure>>,
    pub accept: F,
}
impl<F: Fn(&mut ConversationContext, NumericInput) -> PromptTransition> ValidatingPrompt
    for NumericPrompt<F>
{
    type Input = NumericInput;
    fn prompt_text(&self, _: &ConversationContext) -> String {
        self.message.clone()
    }
    fn validate(
        &self,
        context: &ConversationContext,
        input: &str,
    ) -> Result<NumericInput, Option<String>> {
        let Some(value) = NumericInput::parse(input) else {
            return Err(self
                .input_not_numeric
                .as_ref()
                .and_then(|callback| callback(context, input)));
        };
        if self
            .is_number_valid
            .as_ref()
            .is_none_or(|validate| validate(context, &value))
        {
            Ok(value)
        } else {
            Err(self
                .failed_validation
                .as_ref()
                .and_then(|callback| callback(context, &value)))
        }
    }
    fn accept_validated_input(
        &self,
        context: &mut ConversationContext,
        value: NumericInput,
    ) -> PromptTransition {
        (self.accept)(context, value)
    }
}

pub struct PlayerNamePrompt<F> {
    pub message: String,
    pub invalid: Option<String>,
    pub accept: F,
}
impl<F: Fn(&mut ConversationContext, String) -> PromptTransition> ValidatingPrompt
    for PlayerNamePrompt<F>
{
    type Input = String;
    fn prompt_text(&self, _: &ConversationContext) -> String {
        self.message.clone()
    }
    fn validate(
        &self,
        context: &ConversationContext,
        input: &str,
    ) -> Result<String, Option<String>> {
        context
            .for_whom()
            .find_player(input)
            .ok_or_else(|| self.invalid.clone())
    }
    fn accept_validated_input(
        &self,
        context: &mut ConversationContext,
        value: String,
    ) -> PromptTransition {
        (self.accept)(context, value)
    }
}

/// The pattern callback reports a full match using the host's compiled regex.
pub struct RegexPrompt<M, F> {
    pub message: String,
    pub matches_entire_input: M,
    pub invalid: Option<String>,
    pub accept: F,
}
impl<M: Fn(&str) -> bool, F: Fn(&mut ConversationContext, String) -> PromptTransition>
    ValidatingPrompt for RegexPrompt<M, F>
{
    type Input = String;
    fn prompt_text(&self, _: &ConversationContext) -> String {
        self.message.clone()
    }
    fn validate(&self, _: &ConversationContext, input: &str) -> Result<String, Option<String>> {
        (self.matches_entire_input)(input)
            .then(|| input.into())
            .ok_or_else(|| self.invalid.clone())
    }
    fn accept_validated_input(
        &self,
        context: &mut ConversationContext,
        value: String,
    ) -> PromptTransition {
        (self.accept)(context, value)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Cancellation {
    ExactMatch(String),
    Inactivity,
    Manual(ManuallyAbandonedConversationCanceller),
    PromptTransitionLimit,
    Custom(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConversationAbandonedEvent {
    canceller: Option<Cancellation>,
}
impl ConversationAbandonedEvent {
    pub fn new(canceller: Option<Cancellation>) -> Self {
        Self { canceller }
    }
    pub fn canceller(&self) -> Option<&Cancellation> {
        self.canceller.as_ref()
    }
    pub fn graceful_exit(&self) -> bool {
        self.canceller.is_none()
    }
}
pub trait ConversationAbandonedListener {
    fn conversation_abandoned(
        &self,
        context: &ConversationContext,
        event: &ConversationAbandonedEvent,
    );
}
impl<F: Fn(&ConversationContext, &ConversationAbandonedEvent)> ConversationAbandonedListener for F {
    fn conversation_abandoned(
        &self,
        context: &ConversationContext,
        event: &ConversationAbandonedEvent,
    ) {
        self(context, event);
    }
}

pub trait ConversationCanceller {
    fn clone_for_conversation(&self) -> Box<dyn ConversationCanceller>;
    fn begin(&mut self, _: &ConversationContext, _: Duration) {}
    fn deadline(&self) -> Option<Duration> {
        None
    }
    fn poll(&mut self, _: &ConversationContext, _: Duration) -> Option<Cancellation> {
        None
    }
    fn cancel_based_on_input(
        &mut self,
        context: &ConversationContext,
        input: &str,
        now: Duration,
    ) -> Option<Cancellation>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExactMatchConversationCanceller(pub String);
impl ConversationCanceller for ExactMatchConversationCanceller {
    fn clone_for_conversation(&self) -> Box<dyn ConversationCanceller> {
        Box::new(self.clone())
    }
    fn cancel_based_on_input(
        &mut self,
        _: &ConversationContext,
        input: &str,
        _: Duration,
    ) -> Option<Cancellation> {
        (input == self.0).then(|| Cancellation::ExactMatch(self.0.clone()))
    }
}
pub struct InactivityConversationCanceller {
    timeout: Duration,
    deadline: Option<Duration>,
}
impl InactivityConversationCanceller {
    pub fn new(timeout: Duration) -> Self {
        Self {
            timeout,
            deadline: None,
        }
    }
}
impl ConversationCanceller for InactivityConversationCanceller {
    fn clone_for_conversation(&self) -> Box<dyn ConversationCanceller> {
        Box::new(Self::new(self.timeout))
    }
    fn begin(&mut self, _: &ConversationContext, now: Duration) {
        self.deadline = Some(now.saturating_add(self.timeout));
    }
    fn deadline(&self) -> Option<Duration> {
        self.deadline
    }
    fn poll(&mut self, _: &ConversationContext, now: Duration) -> Option<Cancellation> {
        self.deadline
            .filter(|&deadline| now >= deadline)
            .map(|_| Cancellation::Inactivity)
    }
    fn cancel_based_on_input(
        &mut self,
        context: &ConversationContext,
        _: &str,
        now: Duration,
    ) -> Option<Cancellation> {
        self.begin(context, now);
        None
    }
}

/// Manual abandonment is an event cause and has no input predicate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ManuallyAbandonedConversationCanceller;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ConversationState {
    #[default]
    Unstarted,
    Started,
    Abandoned,
}

type Listener = std::rc::Rc<dyn ConversationAbandonedListener>;
type Prefix = std::rc::Rc<dyn ConversationPrefix>;

pub struct Conversation {
    first: Option<PromptRef>,
    current: Option<PromptRef>,
    state: ConversationState,
    context: ConversationContext,
    modal: bool,
    local_echo_enabled: bool,
    prefix: Prefix,
    cancellers: Vec<Box<dyn ConversationCanceller>>,
    abandoned_listeners: Vec<(u64, Listener)>,
    next_listener: u64,
    last_abandonment: Option<ConversationAbandonedEvent>,
}
impl Conversation {
    pub fn new(
        plugin: Option<String>,
        participant: Box<dyn Conversable>,
        first: Option<PromptRef>,
        session: SessionData,
    ) -> Self {
        Self {
            first,
            current: None,
            state: ConversationState::Unstarted,
            context: ConversationContext {
                plugin,
                participant,
                session,
            },
            modal: true,
            local_echo_enabled: true,
            prefix: std::rc::Rc::new(NullConversationPrefix),
            cancellers: Vec::new(),
            abandoned_listeners: Vec::new(),
            next_listener: 0,
            last_abandonment: None,
        }
    }
    pub fn context(&self) -> &ConversationContext {
        &self.context
    }
    pub fn context_mut(&mut self) -> &mut ConversationContext {
        &mut self.context
    }
    pub fn state(&self) -> ConversationState {
        self.state
    }
    pub fn is_modal(&self) -> bool {
        self.modal
    }
    pub fn is_local_echo_enabled(&self) -> bool {
        self.local_echo_enabled
    }
    pub fn set_local_echo_enabled(&mut self, enabled: bool) {
        self.local_echo_enabled = enabled;
    }
    pub fn prefix(&self) -> &dyn ConversationPrefix {
        self.prefix.as_ref()
    }
    pub fn for_whom(&self) -> &dyn Conversable {
        self.context.for_whom()
    }
    pub fn cancellers(&self) -> &[Box<dyn ConversationCanceller>] {
        &self.cancellers
    }
    pub fn last_abandonment(&self) -> Option<&ConversationAbandonedEvent> {
        self.last_abandonment.as_ref()
    }
    pub fn deadline(&self) -> Option<Duration> {
        if self.state != ConversationState::Started {
            return None;
        }
        self.cancellers
            .iter()
            .filter_map(|canceller| canceller.deadline())
            .min()
    }
    pub fn add_abandoned_listener(&mut self, listener: Listener) -> u64 {
        let id = self.next_listener;
        self.next_listener += 1;
        self.abandoned_listeners.push((id, listener));
        id
    }
    pub fn remove_abandoned_listener(&mut self, id: u64) {
        self.abandoned_listeners
            .retain(|(registered, _)| *registered != id);
    }
    pub fn begin(&mut self, now: Duration) -> bool {
        if self.state == ConversationState::Started
            || !self.context.participant.begin_conversation(self.modal)
        {
            return false;
        }
        self.current.clone_from(&self.first);
        self.state = ConversationState::Started;
        self.last_abandonment = None;
        for canceller in &mut self.cancellers {
            canceller.begin(&self.context, now);
        }
        self.output_next_prompt();
        true
    }
    pub fn accept_input(&mut self, input: &str, now: Duration) {
        if self.state != ConversationState::Started {
            return;
        }
        if self.local_echo_enabled {
            self.send_prefixed(input);
        }
        if let Some(cause) = self
            .cancellers
            .iter_mut()
            .find_map(|canceller| canceller.cancel_based_on_input(&self.context, input, now))
        {
            self.abandon_with(ConversationAbandonedEvent::new(Some(cause)));
            return;
        }
        if let Some(prompt) = self.current.clone() {
            let transition = prompt.accept_input(&mut self.context, Some(input));
            self.transition(transition);
        }
        self.output_next_prompt();
    }
    pub fn poll(&mut self, now: Duration) {
        if self.state == ConversationState::Started
            && let Some(cause) = self
                .cancellers
                .iter_mut()
                .find_map(|canceller| canceller.poll(&self.context, now))
        {
            self.abandon_with(ConversationAbandonedEvent::new(Some(cause)));
        }
    }
    pub fn abandon(&mut self) {
        self.abandon_with(ConversationAbandonedEvent::new(Some(Cancellation::Manual(
            ManuallyAbandonedConversationCanceller,
        ))));
    }
    pub fn abandon_with(&mut self, event: ConversationAbandonedEvent) {
        if self.state == ConversationState::Abandoned {
            return;
        }
        self.state = ConversationState::Abandoned;
        self.current = None;
        self.context.participant.abandon_conversation(&event);
        for (_, listener) in &self.abandoned_listeners {
            listener.conversation_abandoned(&self.context, &event);
        }
        self.last_abandonment = Some(event);
    }
    fn send_prefixed(&mut self, text: &str) {
        let mut message = self.prefix.prefix(&self.context);
        message.push_str(text);
        self.context.participant.send_raw_message(&message);
    }
    fn transition(&mut self, transition: PromptTransition) {
        match transition {
            PromptTransition::Stay => {}
            PromptTransition::Next(prompt) => self.current = Some(prompt),
            PromptTransition::End => self.current = None,
        }
    }
    pub fn output_next_prompt(&mut self) {
        if self.state != ConversationState::Started {
            return;
        }
        for _ in 0..1024 {
            let Some(prompt) = self.current.clone() else {
                self.abandon_with(ConversationAbandonedEvent::new(None));
                return;
            };
            let text = prompt.prompt_text(&self.context);
            self.send_prefixed(&text);
            if prompt.blocks_for_input(&self.context) {
                return;
            }
            let transition = prompt.accept_input(&mut self.context, None);
            if matches!(&transition, PromptTransition::Stay)
                || matches!(&transition, PromptTransition::Next(next) if std::rc::Rc::ptr_eq(next, &prompt))
            {
                break;
            }
            if matches!(transition, PromptTransition::End) {
                self.abandon_with(ConversationAbandonedEvent::new(None));
                return;
            }
            self.transition(transition);
        }
        self.abandon_with(ConversationAbandonedEvent::new(Some(
            Cancellation::PromptTransitionLimit,
        )));
    }
}

pub struct ConversationFactory {
    plugin: String,
    first: Option<PromptRef>,
    session: SessionData,
    modal: bool,
    local_echo_enabled: bool,
    prefix: Prefix,
    cancellers: Vec<Box<dyn ConversationCanceller>>,
    abandoned_listeners: Vec<Listener>,
    player_only_message: Option<String>,
}
impl ConversationFactory {
    pub fn new(plugin: impl Into<String>) -> Self {
        Self {
            plugin: plugin.into(),
            first: END_OF_CONVERSATION,
            session: BTreeMap::new(),
            modal: true,
            local_echo_enabled: true,
            prefix: std::rc::Rc::new(NullConversationPrefix),
            cancellers: Vec::new(),
            abandoned_listeners: Vec::new(),
            player_only_message: None,
        }
    }
    pub fn with_modality(mut self, value: bool) -> Self {
        self.modal = value;
        self
    }
    pub fn with_local_echo(mut self, value: bool) -> Self {
        self.local_echo_enabled = value;
        self
    }
    pub fn with_prefix(mut self, prefix: impl ConversationPrefix + 'static) -> Self {
        self.prefix = std::rc::Rc::new(prefix);
        self
    }
    pub fn with_first_prompt(mut self, first: Option<PromptRef>) -> Self {
        self.first = first;
        self
    }
    pub fn with_initial_session_data(mut self, data: SessionData) -> Self {
        self.session = data;
        self
    }
    pub fn with_escape_sequence(self, escape: impl Into<String>) -> Self {
        self.with_canceller(ExactMatchConversationCanceller(escape.into()))
    }
    pub fn with_timeout(self, timeout: Duration) -> Self {
        self.with_canceller(InactivityConversationCanceller::new(timeout))
    }
    pub fn with_canceller(mut self, canceller: impl ConversationCanceller + 'static) -> Self {
        self.cancellers.push(Box::new(canceller));
        self
    }
    pub fn excludes_non_players(mut self, message: Option<String>) -> Self {
        self.player_only_message = message;
        self
    }
    pub fn add_abandoned_listener(
        mut self,
        listener: impl ConversationAbandonedListener + 'static,
    ) -> Self {
        self.abandoned_listeners.push(std::rc::Rc::new(listener));
        self
    }
    pub fn build(&self, participant: Box<dyn Conversable>) -> Conversation {
        if let Some(message) = &self.player_only_message
            && !participant.is_player()
        {
            let prompt = MessagePrompt {
                message: message.clone(),
                next: |_: &mut ConversationContext| PromptTransition::End,
            };
            return Conversation::new(
                Some(self.plugin.clone()),
                participant,
                Some(std::rc::Rc::new(prompt)),
                BTreeMap::new(),
            );
        }
        let mut conversation = Conversation::new(
            Some(self.plugin.clone()),
            participant,
            self.first.clone(),
            self.session.clone(),
        );
        conversation.modal = self.modal;
        conversation.local_echo_enabled = self.local_echo_enabled;
        conversation.prefix = self.prefix.clone();
        conversation.cancellers = self
            .cancellers
            .iter()
            .map(|canceller| canceller.clone_for_conversation())
            .collect();
        for listener in &self.abandoned_listeners {
            conversation.add_abandoned_listener(listener.clone());
        }
        conversation
    }
}
