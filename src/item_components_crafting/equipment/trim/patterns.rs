super::super::super::identifiers! {
    SENTRY => "sentry",
    DUNE => "dune",
    COAST => "coast",
    WILD => "wild",
    WARD => "ward",
    EYE => "eye",
    VEX => "vex",
    TIDE => "tide",
    SNOUT => "snout",
    RIB => "rib",
    SPIRE => "spire",
    WAYFINDER => "wayfinder",
    SHAPER => "shaper",
    SILENCE => "silence",
    RAISER => "raiser",
    HOST => "host",
    FLOW => "flow",
    BOLT => "bolt",
}

pub fn bootstrap() -> impl Iterator<Item = (&'static str, &'static str, String, bool)> {
    IDS.iter().copied().map(|id| {
        let key = super::super::super::Identifier::parse(id).expect("built-in trim key");
        (id, id, super::description_id("trim_pattern", &key), false)
    })
}
