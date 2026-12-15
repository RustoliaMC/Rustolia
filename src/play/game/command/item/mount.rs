//! Native mount storage is shared with HorseInventoryMenu. Resolve it on
//! the live owner so equipment and cargo changes retain movement state,
//! passenger leases and any open-menu compare-and-swap protections.
use super::*;
use crate::mobs::{Horse, Kind, Mob};
use crate::nbt::Tag;

pub(super) fn supported(id:&str)->bool {
    Kind::from_id(id).is_some_and(|kind|kind.horse_family() || kind.nautilus() ||
        matches!(kind,Kind::HappyGhast | Kind::Pig | Kind::Strider))
}

fn pack(kind:Kind)->bool{
    kind.llama() || matches!(kind,Kind::Donkey|Kind::Mule)
}

pub(super) fn read(mob:&Mob,slots:&Slots)->io::Result<Vec<(u16,Stack)>> {
    let mut selected=Vec::new();
    for &slot in &slots.ids{
        let stack=match slot {
            105=>mob.horse.armor.clone(),
            106=>mob.saddle.clone(),
            499 if pack(mob.kind)=>mob.horse.chested.then(||Item::new("minecraft:chest",1)).transpose()?,
            500..=514 if mob.horse.chested=>{
                let Some(value)=mob.horse.slots.get(usize::from(slot-500)) else{continue};
                value.clone()
            }
            _=>continue,
        };
        selected.push((slot,stack));
    }
    Ok(selected)
}

fn install(mob:&mut Mob,slot:u16,stack:&Stack)->bool{
    match slot{
        105=>{
            if stack.as_ref().is_some_and(|item|item.count!=1||!Horse::equippable(mob.kind,1,item)){
                return false;
            }
            mob.horse.armor=stack.clone();
        }
        106=>{
            let plain=matches!(mob.kind,Kind::Pig|Kind::Strider);
            if let Some(item)=stack {
                if item.count!=1 || (plain && (item.id!="minecraft:saddle"||item.has_components()||mob.baby()))
                    || (!plain && !Horse::equippable(mob.kind,0,item)){
                    return false;
                }
                if plain{mob.saddle_drop=true;}
            }
            mob.saddle=stack.clone();
        }
        499=>{
            if stack.as_ref().is_some_and(|item|item.id!="minecraft:chest" || mob.horse.chested){
                return false;
            }
            if stack.is_none() && mob.horse.slots.iter().any(Option::is_some) {
                // Do not discard loaded cargo on a chest-only edit.
                return false;
            }
            mob.horse.chested=stack.is_some();
            let n=mob.horse.chest_columns(mob.kind);
            mob.horse.slots.resize(usize::from(n)*3,None);
        }
        500..=514=>{
            let Some(slot)=mob.horse.slots.get_mut(usize::from(slot-500)) else{return false};
            *slot=stack.clone();
        }
        _=>return false,
    }
    true
}

pub(super) fn write(mob:&mut Mob,edit:&Edit,registry:&RegistrySnapshot)->io::Result<Reply>{
    let mut slots=read(mob,&edit.slots)?;
    edit.select(&mut slots,registry)?;
    for (_,stack) in &slots{
        if let Some(item)=stack{
            crate::drops::stack_limit(item,registry)?;
        }
    }
    slots.retain(|(id,item)|install(mob,*id,item));
    if let Some(loot)=&edit.loot{return Ok(loot.entity(&slots,registry));}
    if slots.is_empty(){return Err(invalid("No targets accepted items into specified slots"));}
    let name=match &mob.custom_name{
        Some(name)=>team::Arg(Tag::String(name.as_str().into()),name.clone()),
        None=>super::super::data::entity_name(mob.kind.id()),
    };
    Ok(response::entity(edit,registry,name,slots.len()))
}
