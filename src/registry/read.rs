use super::*;
use flate2::Crc;

const MAX_ENTRIES: usize = 250_000;

pub(super) struct Reader<'a>(pub(super) &'a [u8]);

impl<'a> Reader<'a> {
    pub(super) fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let (value, rest) = self
            .0
            .split_at_checked(n)
            .ok_or_else(|| invalid("truncated registry snapshot"))?;
        self.0 = rest;
        Ok(value)
    }

    pub(super) fn byte(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub(super) fn number(&mut self) -> io::Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub(super) fn length(&mut self, max: usize) -> io::Result<usize> {
        let n = self.number()? as usize;
        if n > max {
            return Err(invalid("registry snapshot count exceeds limit"));
        }
        Ok(n)
    }

    // Identifiers and block property choices are ASCII in both writeUTF
    // and the wire codec. All other encodings are invalid in these fields.
    pub(super) fn text(&mut self, len: usize, resource: bool) -> io::Result<&'a str> {
        let s = std::str::from_utf8(self.take(len)?)
            .map_err(|_| invalid("invalid identifier encoding"))?;
        let valid = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b);
        let ok = if resource {
            s.split_once(':').is_some_and(|(namespace, path)| {
                !namespace.is_empty()
                    && !path.is_empty()
                    && namespace.bytes().all(valid)
                    && path.bytes().all(|b| valid(b) || b == b'/')
            })
        } else {
            !s.is_empty() && s.bytes().all(valid)
        };
        if !ok || len > 1024 {
            return Err(invalid("invalid resource or property name"));
        }
        Ok(s)
    }

    fn string(&mut self, resource: bool) -> io::Result<String> {
        let len = u16::from_be_bytes(self.take(2)?.try_into().unwrap()) as usize;
        Ok(self.text(len, resource)?.to_owned())
    }

    fn tables(&mut self) -> io::Result<BTreeMap<String, Table>> {
        let mut tables = BTreeMap::new();
        let mut left = MAX_ENTRIES;
        for _ in 0..self.length(4096)? {
            let key = self.string(true)?;
            let mut table = Table::default();
            let size = self.length(left)?;
            left -= size;
            for id in 0..size {
                let name = self.string(true)?;
                if table.ids.insert(name.clone(), id as u32).is_some() {
                    return Err(invalid("duplicate registry entry"));
                }
                table.entries.push(name);
            }
            if tables.insert(key, table).is_some() {
                return Err(invalid("duplicate registry"));
            }
        }
        for key in [
            "minecraft:block",
            "minecraft:fluid",
            "minecraft:item",
            "minecraft:dimension",
            "minecraft:dimension_type",
            "minecraft:worldgen/biome",
        ] {
            if tables.get(key).is_none_or(|table| table.entries.is_empty()) {
                return Err(invalid("missing required registry"));
            }
        }
        Ok(tables)
    }

    fn states(&mut self, table: &Table) -> io::Result<States> {
        let mut states = States::default();
        for id in 0..self.length(MAX_ENTRIES)? {
            let name = self.string(true)?;
            if !table.ids.contains_key(&name) {
                return Err(invalid("state belongs to an unknown registry entry"));
            }
            let family = states.families.entry(name.clone()).or_default();
            match self.byte()? {
                0 => {}
                1 if family.base.is_none() => family.base = Some(id as u32),
                _ => return Err(invalid("duplicate or invalid default state")),
            }
            let count = self.byte()?;
            if count > 32 {
                return Err(invalid("too many state properties"));
            }
            let mut properties = Vec::<(String, String)>::new();
            for _ in 0..count {
                let key = self.string(false)?;
                if properties.last().is_some_and(|(last, _)| last >= &key) {
                    return Err(invalid("duplicate or unsorted state property"));
                }
                properties.push((key, self.string(false)?));
            }
            if let Some(&first) = family.ids.first() {
                fn keys((key, _): &(String, String)) -> &str {
                    key.as_str()
                }
                if properties
                    .iter()
                    .map(keys)
                    .ne(states.entries[first as usize].properties.iter().map(keys))
                {
                    return Err(invalid("inconsistent property keys"));
                }
            }
            family.ids.push(id as u32);
            states.entries.push(BlockState { name, properties });
        }
        if states.families.len() != table.entries.len() {
            return Err(invalid("registry entry lacks states"));
        }
        for family in states.families.values_mut() {
            if family.base.is_none() {
                return Err(invalid("missing default state"));
            }
            let props = |id: u32| &states.entries[id as usize].properties;
            family.ids.sort_unstable_by(|&a, &b| props(a).cmp(props(b)));
            if family
                .ids
                .windows(2)
                .any(|ids| props(ids[0]) == props(ids[1]))
            {
                return Err(invalid("duplicate runtime state"));
            }
        }
        Ok(states)
    }
}

impl RegistrySnapshot {
    pub const FORMAT_VERSION: u32 = 10;

    /// Exporters may replace a missing snapshot or a checksummed older format.
    /// Leave current and unknown formats to the full validation in `load`.
    pub fn needs_export(path: impl AsRef<Path>) -> io::Result<bool> {
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
            Err(error) => return Err(error),
        };
        let mut header = [0; 8];
        file.read_exact(&mut header)?;
        let mut input = Reader(&header);
        if input.take(4)? != b"RREG" || !(1..Self::FORMAT_VERSION).contains(&input.number()?) {
            return Ok(false);
        }
        // A flipped version bit in a current snapshot must not mask corruption.
        let mut bytes = header.to_vec();
        file.take((MAX_BYTES + 1 - header.len()) as u64)
            .read_to_end(&mut bytes)?;
        Self::checked_payload(&bytes)?;
        Ok(true)
    }

    fn checked_payload(bytes: &[u8]) -> io::Result<&[u8]> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid("registry snapshot exceeds size limit"));
        }
        let (bytes, checksum) = bytes
            .split_last_chunk::<4>()
            .ok_or_else(|| invalid("truncated registry snapshot"))?;
        let mut crc = Crc::new();
        crc.update(bytes);
        if crc.sum() != u32::from_be_bytes(*checksum) {
            return Err(invalid("registry snapshot checksum mismatch"));
        }
        Ok(bytes)
    }

    /// Accept only the snapshot format and game versions of this port.
    pub fn from_bytes(bytes: &[u8]) -> io::Result<Self> {
        let mut input = Reader(Self::checked_payload(bytes)?);
        let magic = input.take(4)?;
        let format = input.number()?;
        if magic != b"RREG" || !(7..=Self::FORMAT_VERSION).contains(&format) {
            return Err(invalid(
                "unsupported registry snapshot format, regenerate with rustoliaRegistryDump",
            ));
        }
        let protocol = input.number()?;
        let data_version = input.number()?;
        if protocol != 777 || data_version != crate::chunk::DATA_VERSION as u32 {
            return Err(invalid(
                "registry snapshot targets another Minecraft version",
            ));
        }
        let tables = input.tables()?;
        let blocks = input.states(&tables["minecraft:block"])?;
        let fluids = input.states(&tables["minecraft:fluid"])?;
        let mut metadata = input.metadata(
            &blocks,
            &fluids,
            tables["minecraft:item"].entries.len(),
            format >= 9,
        )?;
        let tools = input.mining_tools(
            tables["minecraft:item"].entries.len(),
            tables["minecraft:block"].entries.len(),
        )?;
        let mut songs = HashMap::new();
        let packets = input.configuration(&tables, &mut songs)?;
        let displays = if format == 7 {
            Vec::new()
        } else {
            input.item_displays(&tables["minecraft:item"].entries)?
        };
        if format >= 9 {
            input.blast_properties(&mut metadata)?;
        }
        if format >= 10 {
            let sounds = tables
                .get("minecraft:sound_event")
                .ok_or_else(|| invalid("missing sound registry"))?;
            input.sound_properties(&mut metadata, sounds.entries.len())?;
        }
        if !input.0.is_empty() {
            return Err(invalid("trailing registry snapshot data"));
        }
        Ok(Self {
            protocol,
            data_version,
            tables: tables.into(),
            stat_names: Default::default(),
            damage_types: Default::default(),
            damage_tags: Default::default(),
            blocks,
            fluids,
            metadata,
            tools,
            packets,
            songs,
            displays,
        })
    }
}
