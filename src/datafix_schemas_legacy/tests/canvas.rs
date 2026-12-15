use super::*;

/// Key order observed in the pinned Canvas DataFixers registry.
const CANVAS_KEYS: &[u16] = &[
    990, 1000, 1010, 1020, 1050, 1060, 1070, 1080, 1090, 1100, 1110, 1130, 1350, 1430, 1470, 1650,
    5010, 5020, 5050, 7000, 7010, 7020, 7030, 7040, 7050, 8040, 8060, 8080, 8081, 8130, 8160, 8200,
    10220, 11250, 13440, 14460, 14500, 14510, 14511, 14512, 14513, 14514, 14515, 14516, 14517,
    14560, 14580, 14600, 14660, 14700, 14740, 14750, 14800, 14810, 14830, 14840, 14860, 14870,
    14880, 14900, 14920, 14930, 14940, 14960, 15000, 15010, 15020, 15060, 15100, 15140, 15150,
    16240, 18000, 18010, 18020, 18030, 19040, 19050, 19060, 19090, 19110, 19140, 19170, 19180,
    19200, 19250, 19280, 19290, 19310, 19360, 19460, 19480, 19530, 19550, 19610, 19630, 21000,
    22020, 22090, 22110, 22180,
];

fn key(schema: Schema) -> u16 {
    schema.version().major * 10 + u16::from(schema.version().minor)
}

#[test]
fn every_canvas_schema_key_has_the_expected_parent() {
    let end = schema_at(SchemaVersion::new(2499, 0)).unwrap();
    assert_eq!(end.version(), SchemaVersion::new(2218, 0));
    assert!(
        end.ancestors()
            .map(key)
            .eq(CANVAS_KEYS.iter().rev().copied())
    );
    assert!(schema_at(SchemaVersion::new(98, 9)).is_none());
    assert!(schema_at(SchemaVersion::new(2500, 0)).is_none());
    assert!(schema_at(SchemaVersion::new(1451, 255)).is_none());
    assert!(Schema::exact(SchemaVersion::new(1503, 0)).is_none());
    assert_eq!(schema_at(SchemaVersion::new(1451, 9)), Some(at(1451, 7)));
    assert_eq!(schema_at(SchemaVersion::new(1503, 0)), Some(at(1502, 0)));
}

#[test]
fn registry_layouts_match_canvas_at_all_legacy_keys() {
    let mut samples = CANVAS_TEMPLATES.iter().peekable();
    let mut expected_signature = 0;
    for definition in LEGACY_SCHEMAS {
        let schema = Schema::exact(definition.version).unwrap();
        if let Some(&&(version, expected)) = samples.peek()
            && key(schema) == version
        {
            samples.next();
            let mut source = format!("V{}", definition.version.major);
            if definition.version.minor != 0 {
                source.push_str(&format!("_{}", definition.version.minor));
            }
            assert_eq!(definition.source, format!("{source}.java"));
            expected_signature = expected;
        } else {
            assert!(matches!(
                definition.source,
                "Schema.java" | "NamespacedSchema.java"
            ));
        }
        assert_eq!(
            Fingerprint::of(schema),
            expected_signature,
            "{definition:?}"
        );
    }
    assert_eq!(samples.count(), 0);
}

struct Fingerprint(u64);

impl Fingerprint {
    fn atom(&mut self, value: &str) {
        for byte in value.bytes().chain([0]) {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }

    fn of(schema: Schema) -> u64 {
        let mut result = Self(0xcbf29ce484222325);
        for (kind, registry) in [("entities", Entity), ("blocks", BlockEntity)] {
            result.atom(kind);
            result.choices(schema.choices(registry), schema);
        }
        result.atom("refs");
        for (&name, registration) in schema.types() {
            result.atom(name);
            result.atom(if registration.recursive {
                "true"
            } else {
                "false"
            });
            result.template(&registration.template, schema);
        }
        result.atom("end");
        result.0
    }

    fn choices(&mut self, choices: &BTreeMap<&str, TypeTemplate>, schema: Schema) {
        for (&id, template) in choices {
            self.atom(id);
            self.template(template, schema);
        }
        self.atom("end");
    }

    fn template(&mut self, value: &TypeTemplate, schema: Schema) {
        match value {
            Remainder => self.atom("Remainder"),
            Int => self.atom("Int"),
            String => self.atom("String"),
            NamespacedString => self.atom("NamespacedString"),
            Ref(name) => {
                self.atom("Ref");
                self.atom(name);
                assert!(
                    schema.type_registration(name).is_some(),
                    "unresolved {name} in {schema:?}"
                );
            }
            List(child) | Optional(child) => {
                self.atom(if matches!(value, List(_)) {
                    "List"
                } else {
                    "Optional"
                });
                self.template(child, schema);
            }
            CompoundList(left, right) | Or(left, right) => {
                self.atom(if matches!(value, Or(..)) {
                    "Or"
                } else {
                    "CompoundList"
                });
                self.template(left, schema);
                self.template(right, schema);
            }
            And(children) => {
                self.atom("And");
                for child in children {
                    self.template(child, schema);
                }
                self.atom("end");
            }
            Field(name, child) => {
                self.atom("Field");
                self.atom(name);
                self.template(child, schema);
            }
            Fields {
                optional,
                fields,
                tail,
            } => {
                self.atom(if *optional {
                    "OptionalFields"
                } else {
                    "Fields"
                });
                for (name, child) in fields {
                    self.atom(name);
                    self.template(child, schema);
                }
                self.atom("end");
                if let Some(tail) = tail {
                    self.template(tail, schema);
                }
                self.atom("end");
            }
            RegistryChoice { tag, key, registry } => {
                self.atom("RegistryChoice");
                self.atom(tag);
                self.template(key, schema);
                self.atom(match registry {
                    Entity => "Entity",
                    BlockEntity => "BlockEntity",
                });
            }
            TaggedChoice { tag, key, choices } => {
                self.atom("TaggedChoice");
                self.atom(tag);
                self.template(key, schema);
                self.choices(choices, schema);
            }
            Hook {
                template,
                before_read,
                after_write,
            } => {
                self.atom("Hook");
                self.template(template, schema);
                self.hook(*before_read);
                self.hook(*after_write);
            }
        }
    }

    fn hook(&mut self, hook: SchemaHook) {
        self.atom(match hook {
            SchemaHook::Identity => "Identity",
            SchemaHook::AddItemNamesV99 => "V99.ADD_NAMES",
            SchemaHook::AddItemNamesV704 => "V704.ADD_NAMES",
            SchemaHook::AddItemNamesV705 => "V705.ADD_NAMES",
            SchemaHook::UnpackObjectiveId => "V1451_6.UNPACK_OBJECTIVE_ID",
            SchemaHook::RepackObjectiveId => "V1451_6.REPACK_OBJECTIVE_ID",
        });
    }
}

/// Fingerprints of the original Canvas DSL registrations by source version.
/// Each covers the full inherited maps, including templates and recursive flags.
const CANVAS_TEMPLATES: &[(u16, u64)] = &[
    (990, 0x56c6c1db418935a6),
    (1000, 0x34ee404f309edb9a),
    (1020, 0xe6c7227c22f4179a),
    (1060, 0x39fbd23a0282bfa5),
    (1070, 0x13caee8da0f0d958),
    (1350, 0x18786f72e08e7dea),
    (1430, 0x2d096bf5de6f675f),
    (5010, 0xaceacaa788a85c04),
    (7000, 0x074ac71a1ee58398),
    (7010, 0x2a3e051caa33593d),
    (7020, 0x2cdb98267d619b37),
    (7030, 0x748a1d1031f4ed95),
    (7040, 0xc98df795693e4cad),
    (7050, 0x75b155bd6432ceeb),
    (8080, 0x613defbd92e6f7b6),
    (10220, 0xc067b499b802f58c),
    (11250, 0x40b9dec7c35406f9),
    (14510, 0xc0af568604940940),
    (14511, 0xe64981882e74ad80),
    (14512, 0x7d16f381f79b29e4),
    (14513, 0xf5faa41631d8950a),
    (14514, 0xd70a78eed02d5fa4),
    (14515, 0xafa912b9f1bbdfab),
    (14516, 0x0e9ea8a0255a7338),
    (14580, 0x6f6393b573acc97f),
    (14600, 0x6f6393b573acc97f),
    (14660, 0xbcf8f6fda612b599),
    (14700, 0x2e41591c00f32d8f),
    (14810, 0x3c6b7f46b325dc63),
    (14830, 0xee9ba07b212ac1ac),
    (14860, 0x9645ee83e200d6f2),
    (14880, 0x9d8e4570f694710a),
    (15100, 0xbd8319c169d6d250),
    (18000, 0x4ebbf27b82bfd525),
    (18010, 0x096a2c9d802298bf),
    (19040, 0xaa8d29d5fd6ed355),
    (19060, 0x2ca1e59683d579f8),
    (19090, 0x3feba95f0b551127),
    (19200, 0x7947fc42092eb567),
    (19280, 0x317ca1260f9424d5),
    (19290, 0x4439c629a32ac620),
    (19310, 0x7824fdb78d06a05d),
    (21000, 0xd832773d4cc2fc40),
];
