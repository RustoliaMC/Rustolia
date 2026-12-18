//! Configuration-object streaming with an explicit codec boundary.

use std::io::{self, BufRead, BufReader, Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wrapper {
    #[serde(rename = "==")]
    pub alias: String,
    #[serde(flatten)]
    pub values: Map<String, Value>,
}

impl Wrapper {
    pub fn new(alias: impl Into<String>, mut values: Map<String, Value>) -> Self {
        values.remove("==");
        Self {
            alias: alias.into(),
            values,
        }
    }
}

pub trait BukkitObjectCodec {
    type Object;
    fn wrap(&self, object: &Self::Object) -> io::Result<Wrapper>;
    fn unwrap(&self, wrapper: Wrapper) -> io::Result<Self::Object>;
}

pub struct BukkitObjectOutputStream<W> {
    output: W,
}

impl<W: Write> BukkitObjectOutputStream<W> {
    pub fn new(output: W) -> Self {
        Self { output }
    }

    pub fn write_object<C: BukkitObjectCodec>(
        &mut self,
        object: &C::Object,
        codec: &C,
    ) -> io::Result<()> {
        let wrapper = codec.wrap(object)?;
        serde_json::to_writer(&mut self.output, &wrapper)?;
        self.output.write_all(b"\n")
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
    pub fn into_inner(self) -> W {
        self.output
    }
}

pub struct BukkitObjectInputStream<R> {
    input: BufReader<R>,
}

impl<R: Read> BukkitObjectInputStream<R> {
    pub fn new(input: R) -> Self {
        Self {
            input: BufReader::new(input),
        }
    }

    pub fn read_object<C: BukkitObjectCodec>(
        &mut self,
        codec: &C,
    ) -> io::Result<Option<C::Object>> {
        let mut record = String::new();
        if self.input.read_line(&mut record)? == 0 {
            return Ok(None);
        }
        let wrapper: Wrapper = serde_json::from_str(&record)?;
        codec.unwrap(wrapper).map(Some)
    }
}
