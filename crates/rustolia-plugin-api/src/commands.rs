// SPDX-License-Identifier: GPL-3.0-only
use crate::{PluginContext, Result, Uuid, text::Component};
use std::sync::Arc;
#[derive(Clone, Copy, Debug)]
pub enum CommandSender {
    Player(Uuid),
    Console,
    CommandBlock(Uuid, crate::world::BlockPos),
    Entity(Uuid),
    Custom(u64),
}
#[derive(Clone, Debug)]
pub struct CommandContext {
    pub sender: CommandSender,
    pub label: String,
    pub args: Vec<String>,
}
impl CommandContext {
    pub fn reply(&self, ctx: &PluginContext, message: Component) -> Result {
        match self.sender {
            CommandSender::Player(id) => ctx.send_message(id, message),
            _ => {
                use crate::text::Content;
                let line: String = message
                    .0
                    .into_iter()
                    .map(|s| match s.value {
                        Content::Plain(t) => t,
                        Content::Translatable(key, args) if !args.is_empty() => {
                            format!("{key} ({})", args.join(", "))
                        }
                        Content::Translatable(key, _) => key,
                    })
                    .collect();
                ctx.0.log(&line);
                Ok(())
            }
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum ArgumentType {
    String,
    Int,
    Float,
    Bool,
    Player,
    World,
    BlockPos,
    GreedyString,
}
#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub argument: Option<ArgumentType>,
    pub permission: Option<String>,
    pub parent: Option<u32>,
    pub executable: bool,
}
type Executor = Arc<dyn Fn(&CommandContext) -> bool + Send + Sync>;
#[derive(Clone, Debug)]
pub struct Suggestion {
    pub text: String,
    pub tooltip: Option<Component>,
}
impl From<String> for Suggestion {
    fn from(text: String) -> Self {
        Self {
            text,
            tooltip: None,
        }
    }
}
type Completer = Arc<dyn Fn(&CommandContext) -> Vec<Suggestion> + Send + Sync>;
/// A tree shares one executor and completer. Inspect args to distinguish branches.
#[derive(Clone)]
pub struct CommandBuilder {
    nodes: Vec<Node>,
    cursor: usize,
    executor: Executor,
    completer: Completer,
}
impl CommandBuilder {
    pub fn literal(name: impl Into<String>) -> Self {
        Self {
            nodes: vec![Node {
                name: name.into(),
                argument: None,
                permission: None,
                parent: None,
                executable: false,
            }],
            cursor: 0,
            executor: Arc::new(|_| false),
            completer: Arc::new(|_| Vec::new()),
        }
    }
    fn child(mut self, name: String, argument: Option<ArgumentType>) -> Self {
        self.nodes.push(Node {
            name,
            argument,
            permission: None,
            parent: Some(self.cursor as u32),
            executable: false,
        });
        self.cursor = self.nodes.len() - 1;
        self
    }
    pub fn then_literal(self, name: impl Into<String>) -> Self {
        self.child(name.into(), None)
    }
    pub fn argument(self, name: impl Into<String>, kind: ArgumentType) -> Self {
        self.child(name.into(), Some(kind))
    }
    pub fn parent(mut self) -> Self {
        self.cursor = self.nodes[self.cursor].parent.unwrap_or(0) as usize;
        self
    }
    pub fn permission(mut self, node: impl Into<String>) -> Self {
        self.nodes[self.cursor].permission = Some(node.into());
        self
    }
    pub fn executable(mut self) -> Self {
        self.nodes[self.cursor].executable = true;
        self
    }
    pub fn executes(mut self, f: impl Fn(&CommandContext) -> bool + Send + Sync + 'static) -> Self {
        self.executor = Arc::new(f);
        self.executable()
    }
    pub fn suggests(
        mut self,
        f: impl Fn(&CommandContext) -> Vec<String> + Send + Sync + 'static,
    ) -> Self {
        self.completer = Arc::new(move |ctx| f(ctx).into_iter().map(Into::into).collect());
        self
    }
    pub fn suggests_with_tooltips(
        mut self,
        f: impl Fn(&CommandContext) -> Vec<Suggestion> + Send + Sync + 'static,
    ) -> Self {
        self.completer = Arc::new(f);
        self
    }
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }
    pub fn execute(&self, ctx: &CommandContext) -> bool {
        (self.executor)(ctx)
    }
    pub fn complete(&self, ctx: &CommandContext) -> Vec<String> {
        self.suggestions(ctx).into_iter().map(|s| s.text).collect()
    }
    pub fn suggestions(&self, ctx: &CommandContext) -> Vec<Suggestion> {
        (self.completer)(ctx)
    }
}

#[derive(Default, Clone)]
pub struct CommandMap(std::collections::BTreeMap<String, CommandBuilder>);
impl CommandMap {
    pub fn register(&mut self, command: CommandBuilder) -> Result {
        let name = command.nodes()[0].name.to_ascii_lowercase();
        if name.is_empty() || name.chars().any(|c| c.is_whitespace() || c == '/') {
            return Err("invalid command label".into());
        }
        if self.0.contains_key(&name) {
            return Err("duplicate command".into());
        }
        self.0.insert(name, command);
        Ok(())
    }
    pub fn get_command(&self, label: &str) -> Option<&CommandBuilder> {
        self.0.get(&label.to_ascii_lowercase())
    }
    pub fn lookup(&self, label: &str) -> Option<&CommandBuilder> {
        self.get_command(label)
    }
    pub fn unregister(&mut self, label: &str) -> Option<CommandBuilder> {
        self.0.remove(&label.to_ascii_lowercase())
    }
    pub fn update_commands(&self, ctx: &PluginContext, player: Uuid) -> Result {
        ctx.update_commands(player)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lookup_keeps_rich_completions() {
        let mut map = CommandMap::default();
        map.register(CommandBuilder::literal("Demo").suggests_with_tooltips(|_| {
            vec![Suggestion {
                text: "go".into(),
                tooltip: Some(Component::text("Start")),
            }]
        }))
        .unwrap();
        assert!(map.register(CommandBuilder::literal("demo")).is_err());
        let ctx = CommandContext {
            sender: CommandSender::Custom(42),
            label: "demo".into(),
            args: vec![],
        };
        let command = map.lookup("DEMO").unwrap();
        assert!(command.suggestions(&ctx)[0].tooltip.is_some());
        assert_eq!(command.complete(&ctx), ["go"]);
        assert!(map.unregister("demo").is_some());
        assert!(map.lookup("Demo").is_none());
    }
}
