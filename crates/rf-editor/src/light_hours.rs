//! The hours an entity's lights are on.
//!
//! A prop's lights are its archetype's, each with the hours it's on
//! (`timeFlags`, a bit an hour): the game's torches, candles and many lamps
//! are on by night only, which leaves a crypt or a cave dark by day. The
//! game's interiors change a light for one entity by giving the entity its
//! own copy of the archetype's `CExtensionDefLightEffect`, in which every
//! light names the one it replaces (`overrideHash`, that light's `lightId`)
//! and has a `lightId` of its own, and the extension has no name. A copy
//! that names nothing is a second, loose light: in the game one on a bone
//! (a bulkhead light's, a floor lamp's) then stays dark.

use std::collections::HashSet;

use rf_formats::formats::databag::{DataBag, Value};
use rf_formats::hash::joaat;
use rf_game::lights::is_light_effect;

const EXTENSIONS: &str = "extensions";
const INSTANCES: &str = "instances";
const LIGHT_ID: &str = "lightId";
const OVERRIDE: &str = "overrideHash";
const TIME_FLAGS: &str = "timeFlags";

/// Every hour.
pub const ALWAYS: u32 = 0x00FF_FFFF;

/// The `lightId` of an entity's own light, from that of the light it replaces.
fn own_id(replaced: u32) -> u32 {
    joaat(&format!("{replaced:08x}_own"))
}

/// An archetype's light extensions (what [`set`] copies from).
pub fn extensions(archetype: &DataBag) -> Vec<DataBag> {
    let all = archetype.bags(EXTENSIONS).unwrap_or_default().iter().flatten();
    all.filter(|e| is_light_effect(e)).cloned().collect()
}

/// Sets the hours every light of an entity is on (`hours`, a bit an hour),
/// given its archetype's light extensions; with `None` the entity's own
/// lights go, and it has its archetype's again. False when nothing changed.
pub fn set(def: &mut DataBag, archetype: &[DataBag], hours: Option<u32>) -> bool {
    let mut extensions: Vec<Option<DataBag>> = def.bags(EXTENSIONS).map(<[_]>::to_vec).unwrap_or_default();
    let mut changed = false;
    match hours {
        None => {
            let had = extensions.len();
            extensions.retain(|e| e.as_ref().is_none_or(|e| !is_light_effect(e)));
            changed = extensions.len() != had;
        }
        Some(hours) => {
            let hours = hours & ALWAYS;
            let of_archetype: HashSet<u32> = archetype
                .iter()
                .flat_map(|e| e.bags(INSTANCES).unwrap_or_default().iter().flatten())
                .map(|l| l.u32(LIGHT_ID))
                .collect();
            // The entity's own: at the hours, and those copied without naming what they replace made to.
            let mut replaced = HashSet::new();
            for e in extensions.iter_mut().flatten().filter(|e| is_light_effect(e)) {
                for l in e.bags_mut(INSTANCES).into_iter().flatten().flatten() {
                    let id = l.u32(LIGHT_ID);
                    if l.u32(OVERRIDE) == 0 && of_archetype.contains(&id) {
                        l.set_u32(OVERRIDE, id);
                        l.set_u32(LIGHT_ID, own_id(id));
                        changed = true;
                    }
                    changed |= l.u32(TIME_FLAGS) != hours;
                    l.set_u32(TIME_FLAGS, hours);
                    replaced.insert(l.u32(OVERRIDE));
                }
            }
            // Copies of the archetype's others.
            for e in archetype {
                let mut copy = e.clone();
                copy.set_hash("name", 0);
                let Some(lights) = copy.bags_mut(INSTANCES) else { continue };
                lights.retain(|l| l.as_ref().is_some_and(|l| !replaced.contains(&l.u32(LIGHT_ID))));
                for l in lights.iter_mut().flatten() {
                    let id = l.u32(LIGHT_ID);
                    l.set_u32(OVERRIDE, id);
                    l.set_u32(LIGHT_ID, own_id(id));
                    l.set_u32(TIME_FLAGS, hours);
                }
                if !lights.is_empty() {
                    extensions.push(Some(copy));
                    changed = true;
                }
            }
        }
    }
    if !changed {
        return false;
    }
    def.set_object(EXTENSIONS, (!extensions.is_empty()).then_some(Value::Bags(extensions)));
    true
}

#[cfg(test)]
mod tests {
    use rf_formats::formats::meta::Meta;
    use rf_game::lights::{archetype_lights, entity_lights};

    use super::*;

    /// An archetype with two lights, on from 21 to 5.
    fn archetype() -> DataBag {
        let mut a = Meta::create("CBaseArchetypeDef").unwrap();
        let mut e = Meta::create("CExtensionDefLightEffect").unwrap();
        e.set_hash("name", joaat("p_lamp"));
        let light = |id: u32| {
            let mut l = Meta::create("CLightAttrDef").unwrap();
            l.set_u32(LIGHT_ID, id);
            l.set_u32(TIME_FLAGS, 0x00E0_003F);
            Some(l)
        };
        e.set_object(INSTANCES, Some(Value::Bags(vec![light(11), light(22)])));
        a.set_object(EXTENSIONS, Some(Value::Bags(vec![Some(e)])));
        a
    }

    #[test]
    fn an_entity_gets_its_own_lights_as_the_games_interiors_have_them() {
        let a = archetype();
        let (of_archetype, lights) = (extensions(&a), archetype_lights(&a));
        let mut def = Meta::create("CEntityDef").unwrap();
        assert!(set(&mut def, &of_archetype, Some(ALWAYS)));
        let own = archetype_lights(&def);
        assert_eq!(own.iter().map(|l| (l.overrides, l.time_flags)).collect::<Vec<_>>(), [(11, ALWAYS), (22, ALWAYS)]);
        assert!(own.iter().all(|l| l.id != l.overrides && l.id != 0));
        assert_eq!(def.bags(EXTENSIONS).unwrap()[0].as_ref().unwrap().hash("name"), 0);
        // They stand for the archetype's: two lights still, at every hour.
        let shown = entity_lights(&lights, &own);
        assert_eq!(shown.len(), 2);
        assert!(shown.iter().all(|l| l.active_at(12)));

        // Other hours change the same lights; the same hours change nothing.
        assert!(set(&mut def, &of_archetype, Some(1)));
        assert!(!set(&mut def, &of_archetype, Some(1)));
        assert_eq!(archetype_lights(&def).iter().map(|l| l.time_flags).collect::<Vec<_>>(), [1, 1]);
        // And back to the archetype's.
        assert!(set(&mut def, &of_archetype, None));
        assert!(archetype_lights(&def).is_empty());
        assert!(!set(&mut def, &of_archetype, None));
    }

    #[test]
    fn a_copy_that_names_nothing_is_made_to() {
        let a = archetype();
        let of_archetype = extensions(&a);
        let mut def = Meta::create("CEntityDef").unwrap();
        def.set_object(EXTENSIONS, Some(Value::Bags(vec![Some(of_archetype[0].clone())])));
        assert!(set(&mut def, &of_archetype, Some(ALWAYS)));
        let own = archetype_lights(&def);
        assert_eq!(own.iter().map(|l| l.overrides).collect::<Vec<_>>(), [11, 22]);
        assert_eq!(def.bags(EXTENSIONS).unwrap().len(), 1);
    }
}
