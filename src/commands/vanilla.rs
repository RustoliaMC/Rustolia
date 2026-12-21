use super::{
    Command, CommandError, CommandKind, FunctionArguments, FunctionCall, PlayerSelector,
    time_number, time_ticks,
};
use crate::data_core::Identifier;

#[derive(Clone, Debug, PartialEq)]
pub enum Schedule {
    Function {
        call: FunctionCall,
        ticks: i32,
        replace: bool,
    },
    Clear(Identifier),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Return {
    Value(i32),
    Fail,
    Run(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    Show(PlayerSelector, String),
    Clear(PlayerSelector),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProfileQuery {
    Name(String),
    Id([u8; 16]),
    Entity(ProfileEntity),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProfileEntity(pub(crate) super::data::Selector);

#[derive(Clone, Debug, PartialEq)]
pub enum Debug {
    Start,
    Stop,
    Function(FunctionCall),
}

fn identifier(text: &str) -> Result<Identifier, CommandError> {
    Identifier::parse(text).map_err(|_| CommandError("Expected a resource identifier"))
}

fn function(text: &str) -> Result<FunctionCall, CommandError> {
    let tag = text.starts_with('#');
    Ok(FunctionCall {
        id: identifier(text.strip_prefix('#').unwrap_or(text))?,
        tag,
        arguments: FunctionArguments::None,
    })
}

pub(super) fn parse(kind: CommandKind, args: &str) -> Result<Command, CommandError> {
    let args = args.trim();
    let (action, tail) = args
        .split_once(' ')
        .map_or((args, ""), |(a, b)| (a, b.trim_start()));
    let command = match kind {
        CommandKind::Stop if args.is_empty() => Command::Stop,
        CommandKind::Schedule => Command::Schedule(parse_schedule(args)?),
        CommandKind::Return => Command::Return(parse_return(args)?),
        CommandKind::Dialog => {
            let mut remainder = tail;
            let targets = PlayerSelector::parse(&mut remainder)?;
            let remainder = remainder.trim();
            Command::Dialog(match action {
                "show" if remainder.starts_with('{') => Dialog::Show(targets, remainder.into()),
                "show" => Dialog::Show(targets, identifier(remainder)?.to_string()),
                "clear" if remainder.is_empty() => Dialog::Clear(targets),
                _ => {
                    return Err(CommandError(
                        "Usage: /dialog <show|clear> <targets> [dialog]",
                    ));
                }
            })
        }
        CommandKind::FetchProfile => Command::FetchProfile(match action {
            "name" if !tail.is_empty() => ProfileQuery::Name(tail.into()),
            "id" => ProfileQuery::Id({
                use crate::command_args::{Argument, Reader, basic::UuidArgument};
                let mut reader = Reader::new(tail);
                UuidArgument
                    .parse(&mut reader)
                    .ok()
                    .filter(|_| reader.remaining().is_empty())
                    .ok_or(CommandError("Invalid UUID"))?
            }),
            "entity" => {
                let mut input = tail;
                let selector = super::data::Selector::read_entities(&mut input, false)
                    .map_err(|_| CommandError("Expected a single entity"))?;
                if !input.trim().is_empty() {
                    return Err(super::UNKNOWN);
                }
                ProfileQuery::Entity(ProfileEntity(selector))
            }
            _ => return Err(CommandError("Usage: /fetchprofile <name|id|entity> ...")),
        }),
        CommandKind::Debug => Command::Debug(match (action, tail) {
            ("start", "") => Debug::Start,
            ("stop", "") => Debug::Stop,
            ("function", id) => Debug::Function(function(id)?),
            _ => return Err(CommandError("Usage: /debug <start|stop|function>")),
        }),
        CommandKind::Perf => Command::Perf(match args {
            "start" => true,
            "stop" => false,
            _ => return Err(CommandError("Usage: /perf <start|stop>")),
        }),
        CommandKind::Test => {
            let input = if args == "runall" {
                "test run *".into()
            } else {
                format!("test {args}")
            };
            Command::Test(
                crate::gametest::TestCommand::parse(&input, false)
                    .map_err(|_| CommandError("Invalid /test subcommand or arguments"))?,
            )
        }
        _ => return Err(super::UNKNOWN),
    };
    Ok(command)
}

pub(crate) fn parse_schedule(args: &str) -> Result<Schedule, CommandError> {
    let args = args.trim();
    let (action, tail) = args
        .split_once(' ')
        .map_or((args, ""), |(a, b)| (a, b.trim_start()));
    let mut words = tail.split_ascii_whitespace();
    Ok(match action {
        "function" => {
            let call = function(words.next().unwrap_or_default())?;
            let (number, unit) = words
                .next()
                .and_then(time_number)
                .ok_or(CommandError("Expected a duration"))?;
            let ticks = time_ticks(number, unit)?;
            if ticks <= 0 {
                return Err(CommandError(
                    "Scheduled functions require a delay of at least one tick",
                ));
            }
            let replace = match (words.next(), words.next()) {
                (None | Some("replace"), None) => true,
                (Some("append"), None) => false,
                _ => return Err(CommandError("Expected append or replace")),
            };
            Schedule::Function {
                call,
                ticks,
                replace,
            }
        }
        "clear" => Schedule::Clear(identifier(tail)?),
        _ => return Err(CommandError("Usage: /schedule <function|clear> ...")),
    })
}

pub(crate) fn parse_return(args: &str) -> Result<Return, CommandError> {
    match args.trim() {
        "fail" => Ok(Return::Fail),
        args if args.starts_with("run ") => {
            let command = args[4..].trim_start();
            if command.is_empty() || command.starts_with('/') {
                return Err(super::UNKNOWN);
            }
            Ok(Return::Run(command.into()))
        }
        args => integer(args).map(Return::Value),
    }
}

fn integer(text: &str) -> Result<i32, CommandError> {
    if text.starts_with('+') {
        return Err(CommandError("Expected an integer"));
    }
    text.parse()
        .map_err(|_| CommandError("Expected an integer"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::CommandSet;

    #[test]
    fn dialog_show_and_clear_parsing() {
        let registry = crate::registry::terrain_registry(&[]);
        let parse = |input: &str| CommandSet::all().parse(input, [0.0; 3], &registry);
        // Reference dialogs become a plain identifier string.
        assert!(matches!(
            parse("dialog show @a minecraft:server_links"),
            Ok(Command::Dialog(Dialog::Show(_, dialog)))
                if dialog == "minecraft:server_links"
        ));
        // Inline SNBT definitions are stored verbatim.
        assert!(matches!(
            parse("dialog show @p {type:\"notice\",title:\"Hi\"}"),
            Ok(Command::Dialog(Dialog::Show(_, dialog)))
                if dialog == r#"{type:"notice",title:"Hi"}"#
        ));
        // Clear takes only a target; show requires a dialog.
        assert!(matches!(
            parse("dialog clear @a"),
            Ok(Command::Dialog(Dialog::Clear(_)))
        ));
        for invalid in [
            "dialog show @s",
            "dialog clear @a extra",
            "dialog bogus @a minecraft:server_links",
            "dialog show",
            "dialog",
        ] {
            assert!(!parse(invalid).is_ok(), "{invalid}");
        }
    }

    #[test]
    fn eight_roots_parse_and_reject_incomplete_arguments() {
        let registry = crate::registry::terrain_registry(&[]);
        let parse = |input: &str| CommandSet::all().parse(input, [0.0; 3], &registry);
        assert_eq!(parse("/stop"), Ok(Command::Stop));
        assert_eq!(
            parse("return -2147483648"),
            Ok(Command::Return(Return::Value(i32::MIN)))
        );
        assert_eq!(parse("return fail"), Ok(Command::Return(Return::Fail)));
        assert_eq!(
            parse("return run say hello"),
            Ok(Command::Return(Return::Run("say hello".into())))
        );
        assert!(matches!(
            parse("dialog show @a minecraft:server_links"),
            Ok(Command::Dialog(Dialog::Show(..)))
        ));
        assert!(matches!(
            parse("dialog clear @s"),
            Ok(Command::Dialog(Dialog::Clear(..)))
        ));
        assert_eq!(
            parse("fetchprofile name Steve"),
            Ok(Command::FetchProfile(ProfileQuery::Name("Steve".into())))
        );
        assert_eq!(
            parse("fetchprofile id 01010101-0101-0101-0101-010101010101"),
            Ok(Command::FetchProfile(ProfileQuery::Id([1; 16])))
        );
        assert_eq!(parse("debug start"), Ok(Command::Debug(Debug::Start)));
        assert_eq!(parse("debug stop"), Ok(Command::Debug(Debug::Stop)));
        assert!(matches!(
            parse("debug function #demo:tests"),
            Ok(Command::Debug(Debug::Function(FunctionCall {
                tag: true,
                ..
            })))
        ));
        assert_eq!(parse("perf start"), Ok(Command::Perf(true)));
        assert_eq!(parse("perf stop"), Ok(Command::Perf(false)));
        for valid in [
            "run demo:test 2 true -1 4",
            "runall",
            "clearall 1025",
            "pos p",
            "locate demo:*",
        ] {
            assert!(
                matches!(parse(&format!("test {valid}")), Ok(Command::Test(_))),
                "{valid}"
            );
        }
        for invalid in [
            "stop extra",
            "schedule function f",
            "return 2147483648",
            "return run",
            "dialog show @s",
            "fetchprofile id zz",
            "debug function a b",
            "perf start extra",
            "test run f -1",
            "test locate",
            "test clearall 1 2",
        ] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn schedule_time_units_round_and_default_to_replace() {
        let registry = crate::registry::terrain_registry(&[]);
        let parse = |input: &str| CommandSet::all().parse(input, [0.0; 3], &registry);
        for (delay, expected, replace) in [
            ("2", 2, true),
            ("1.5t", 2, true),
            ("0.5s append", 10, false),
            ("1d replace", 24_000, true),
        ] {
            assert_eq!(
                parse(&format!("schedule function #demo:tests {delay}")),
                Ok(Command::Schedule(Schedule::Function {
                    call: function("#demo:tests").unwrap(),
                    ticks: expected,
                    replace
                }))
            );
        }
        assert!(matches!(
            parse("schedule clear demo:test"),
            Ok(Command::Schedule(Schedule::Clear(_)))
        ));
        for delay in ["0", "-1s", "0.1t", "1m", "1s append extra"] {
            assert!(parse(&format!("schedule function demo:test {delay}")).is_err());
        }
    }
}
