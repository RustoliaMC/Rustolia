//! Canvas ServerPlayer persists each RegionResourceBar.Entry independently.
use super::{Compound, PlayerData, Tag, child_mut, invalid};
use std::io;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarPlacement {
    #[default]
    BossBar,
    ActionBar,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegionBar {
    pub enabled: bool,
    pub placement: BarPlacement,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegionBars {
    pub tps: RegionBar,
    pub ram: RegionBar,
}

impl RegionBar {
    fn read(entry: Option<&Tag>) -> io::Result<Self> {
        let Some(Tag::Compound(fields)) = entry else {
            return Ok(Self::default());
        };
        // NbtOps.getBooleanValue accepts any nonzero numeric value. The
        // optional fields have independent defaults on a partial decode.
        let enabled = match fields.get("enabled") {
            Some(&Tag::Byte(n)) => n != 0,
            Some(&Tag::Short(n)) => n != 0,
            Some(&Tag::Int(n)) => n != 0,
            Some(&Tag::Long(n)) => n != 0,
            Some(&Tag::Float(bits)) => f32::from_bits(bits) != 0.,
            Some(&Tag::Double(bits)) => f64::from_bits(bits) != 0.,
            _ => false,
        };
        let placement = match fields.get("placement") {
            Some(Tag::String(s)) if *s == "ACTION_BAR" => BarPlacement::ActionBar,
            Some(Tag::String(s)) if *s != "BOSS_BAR" => {
                return Err(invalid("unknown Canvas resource bar placement"));
            }
            _ => BarPlacement::BossBar,
        };
        Ok(Self { enabled, placement })
    }

    fn write(self, root: &mut Compound, name: &str) {
        // ServerPlayer always stores both compounds, even for an empty
        // default entry. Leave extension fields in existing records intact.
        if !matches!(root.get(name), Some(Tag::Compound(_))) {
            root.insert(name, Tag::Compound(Compound::new()));
        }
        let fields = child_mut(root, name);
        if self.enabled {
            fields.insert("enabled", Tag::Byte(1));
        } else {
            fields.remove("enabled");
        }
        if self.placement == BarPlacement::ActionBar {
            fields.insert("placement", Tag::String("ACTION_BAR".into()));
        } else {
            fields.remove("placement");
        }
    }
}

impl PlayerData {
    pub fn region_bars(&self) -> io::Result<RegionBars> {
        Ok(RegionBars {
            tps: RegionBar::read(self.root.get("TpsBar"))?,
            ram: RegionBar::read(self.root.get("RamBar"))?,
        })
    }

    pub fn set_region_bars(&mut self, bars: RegionBars) -> io::Result<()> {
        self.region_bars()?;
        bars.tps.write(&mut self.root, "TpsBar");
        bars.ram.write(&mut self.root, "RamBar");
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn region_bar_entries_match_canvas_optional_fields() -> io::Result<()> {
    let mut data = PlayerData::new_creative("Ada", [1; 16], Default::default())?;
    assert_eq!(data.region_bars()?, RegionBars::default());
    let mut bars = RegionBars::default();
    bars.tps.enabled = true;
    bars.ram.placement = BarPlacement::ActionBar;
    data.set_region_bars(bars)?;
    let tps = super::child(data.as_nbt(), "TpsBar")?.unwrap();
    assert_eq!(tps.len(), 1);
    assert_eq!(tps.get("enabled"), Some(&Tag::Byte(1)));
    let ram = child_mut(&mut data.root, "RamBar");
    assert_eq!(ram.len(), 1);
    assert_eq!(
        ram.get("placement"),
        Some(&Tag::String("ACTION_BAR".into()))
    );
    ram.insert("enabled", Tag::Float(0.5_f32.to_bits()));
    ram.insert("extension", Tag::Long(7));
    bars.ram.enabled = true;
    let bytes = crate::nbt::write_file(data.as_nbt()).unwrap();
    let root = crate::nbt::read_file(&bytes, Default::default()).unwrap();
    let mut reopened = PlayerData::from_nbt(root, [1; 16])?;
    assert_eq!(reopened.region_bars()?, bars);
    reopened.set_region_bars(RegionBars::default())?;
    assert!(
        super::child(reopened.as_nbt(), "TpsBar")?
            .unwrap()
            .is_empty()
    );
    let ram = child_mut(&mut reopened.root, "RamBar");
    assert_eq!(ram.len(), 1);
    assert_eq!(ram.get("extension"), Some(&Tag::Long(7)));
    ram.insert("placement", Tag::String("sidebar".into()));
    let before = reopened.root.clone();
    assert!(reopened.set_region_bars(bars).is_err());
    assert_eq!(reopened.root, before);
    Ok(())
}
