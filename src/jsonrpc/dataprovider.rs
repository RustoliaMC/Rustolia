//! Standalone data report for the management protocol.

use std::{fs, io, path::Path};

use super::methods::DiscoveryService;

pub struct JsonRpcApiSchema;

impl JsonRpcApiSchema {
    pub const NAME: &str = "Json RPC API schema";
    pub const FILE_NAME: &str = "json-rpc-api-schema.json";

    pub fn write(reports: &Path) -> io::Result<()> {
        let mut bytes = serde_json::to_vec_pretty(&DiscoveryService::discover())?;
        bytes.push(b'\n');
        fs::create_dir_all(reports)?;
        fs::write(reports.join(Self::FILE_NAME), bytes)
    }
}
