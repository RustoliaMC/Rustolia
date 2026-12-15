//! Command-line options and provider registration for the standalone data generator.

use serde_json::json;
use std::{
    io::{self, Write},
    path::PathBuf,
};

use super::{
    CacheStats, DataGenerator, Identifier, info, invalid,
    metadata::PackMetadataGenerator,
    registries::{RegistriesDatapackGenerator, RegistryLayer},
    structures::{NbtToSnbt, SnbtToNbt, StructureUpdater},
    tags,
};

pub const VERSION: &str = "26.3";
pub const DATA_VERSION: i32 = 5023;
pub const PROTOCOL_VERSION: i32 = 777;
pub const HELP: &str = "\
--help             Show the help menu
--server           Include server generators
--dev              Include development tools
--reports          Include data reports
--validate         Validate inputs
--all              Include all generators
--output <folder>  Output folder (default: generated)
--input <folder>   Input folder (repeatable)
";

#[derive(Clone, Debug)]
pub struct Options {
    pub server: bool,
    pub dev: bool,
    pub reports: bool,
    pub validate: bool,
    pub help: bool,
    pub output: PathBuf,
    pub inputs: Vec<PathBuf>,
}

impl Options {
    pub fn parse(args: impl IntoIterator<Item = String>) -> io::Result<Self> {
        let mut args = args.into_iter().peekable();
        let mut options = Self {
            server: false,
            dev: false,
            reports: false,
            validate: false,
            help: args.peek().is_none(),
            output: "generated".into(),
            inputs: Vec::new(),
        };
        while let Some(arg) = args.next() {
            let (option, value) = arg
                .split_once('=')
                .map_or((arg.as_str(), None), |(option, value)| {
                    (option, Some(value))
                });
            match (option, value) {
                ("--help", None) => options.help = true,
                ("--all", None) => {
                    options.server = true;
                    options.dev = true;
                    options.reports = true;
                }
                ("--server", None) => options.server = true,
                ("--dev", None) => options.dev = true,
                ("--reports", None) => options.reports = true,
                ("--validate", None) => options.validate = true,
                ("--output" | "--input", value) => {
                    let path = match value {
                        Some(value) => PathBuf::from(value),
                        None => args
                            .next_if(|value| !value.starts_with("--"))
                            .ok_or_else(|| invalid(format!("missing path for {option}")))?
                            .into(),
                    };
                    if path.as_os_str().is_empty() {
                        return Err(invalid(format!("empty path for {option}")));
                    }
                    if option == "--output" {
                        options.output = path;
                    } else {
                        options.inputs.push(path);
                    }
                }
                _ => return Err(invalid(format!("unknown data generator option {arg}"))),
            }
        }
        Ok(options)
    }

    pub fn generator(&self) -> io::Result<DataGenerator> {
        let mut generator = DataGenerator::cached(&self.output, VERSION, true);
        let mut server = generator.vanilla_pack(self.server);
        server.add_provider(RegistriesDatapackGenerator::vanilla(RegistryLayer::World))?;
        server.add_provider(RegistriesDatapackGenerator::vanilla(
            RegistryLayer::Reloadable,
        ))?;
        tags::register(&mut server)?;
        info::register(&mut generator.vanilla_pack(self.reports))?;
        for feature in [
            "trade_rebalance",
            "redstone_experiments",
            "minecart_improvements",
        ] {
            let mut pack = generator.builtin_datapack(self.server, feature)?;
            if feature == "trade_rebalance" {
                pack.add_provider(RegistriesDatapackGenerator::trade_rebalance(
                    RegistryLayer::World,
                ))?;
                pack.add_provider(RegistriesDatapackGenerator::trade_rebalance(
                    RegistryLayer::Reloadable,
                ))?;
            }
            pack.add_provider(PackMetadataGenerator::feature_pack(
                json!({"translate": format!("dataPack.{feature}.description")}),
                [Identifier::parse(feature)?],
            ))?;
            if feature == "trade_rebalance" {
                pack.add_provider(tags::TradeRebalanceEnchantmentTagsProvider)?;
                pack.add_provider(tags::TradeRebalanceTradeTagsProvider)?;
            }
        }
        let mut converter = SnbtToNbt::new(self.inputs.clone());
        converter.add_filter(StructureUpdater::default());
        generator
            .vanilla_pack(self.server)
            .add_provider(converter)?;
        generator
            .vanilla_pack(self.dev)
            .add_provider(NbtToSnbt::new(self.inputs.clone()))?;
        Ok(generator)
    }
}

pub fn run(
    args: impl IntoIterator<Item = String>,
    mut stdout: impl Write,
) -> io::Result<Option<CacheStats>> {
    let options = Options::parse(args)?;
    if options.help {
        stdout.write_all(HELP.as_bytes())?;
        return Ok(None);
    }
    options.generator()?.run().map(Some)
}
