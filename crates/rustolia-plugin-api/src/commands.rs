// SPDX-License-Identifier: GPL-3.0-only
use crate::{PluginContext, Result, Uuid, text::Component};
use std::sync::Arc;
#[derive(Clone, Copy, Debug)]
pub enum CommandSender {
    Player(Uuid),
    Console,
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
            CommandSender::Console => {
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
type Completer = Arc<dyn Fn(&CommandContext) -> Vec<String> + Send + Sync>;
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
        (self.completer)(ctx)
    }
}
