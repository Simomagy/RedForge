//! The lights archetypes carry: their `CExtensionDefLightEffect` extensions,
//! read as the C# RedForge's `RDR2Light` reads them.
//!
//! An entity can carry the same extensions, to change its archetype's lights
//! for itself: the game's interiors do it to keep a lamp on by day, or to dim
//! one. Each of its lights names the archetype's light it stands for
//! (`overrideHash`, that light's `lightId`) and has a `lightId` of its own.

use rf_formats::formats::databag::DataBag;

/// How a light shines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightKind {
    Point,
    Spot,
    /// Along a segment (`extents.y` either side of `position`, along `direction`).
    Capsule,
}

/// One light of an archetype (a `CLightAttrDef`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightEffect {
    pub kind: LightKind,
    /// In the archetype's space with the extension's offset, or its bone's when
    /// `bone_tag` names one.
    pub position: [f32; 3],
    pub direction: [f32; 3],
    pub tangent: [f32; 3],
    /// The colour times the intensity, in the game's units (a lantern is
    /// about 15; the moon 1).
    pub colour: [f32; 3],
    /// How far it reaches ("falloff"), how sharply it fades there, and what
    /// its falloff adds to the squared distance.
    pub range: f32,
    pub falloff_exponent: f32,
    pub falloff_bias: f32,
    /// A spot light's cone, half angles in radians.
    pub cone_inner: f32,
    pub cone_outer: f32,
    /// Half the size of a capsule.
    pub extents: [f32; 3],
    /// Bit `h` set when it's on at hour `h`.
    pub time_flags: u32,
    pub flags: u32,
    pub bone_tag: u16,
    /// `lightId`: what an entity's own light names to stand for this one.
    pub id: u32,
    /// `overrideHash`: for an entity's own light, the `lightId` of the
    /// archetype's light it replaces; 0 for a light that replaces none.
    pub overrides: u32,
    /// How far from the camera its shadows show, in metres.
    pub shadow_fade: f32,
    /// Its corona: a glow at the light, this many metres across (0 for none),
    /// and how bright it is.
    pub corona_size: f32,
    pub corona_intensity: f32,
}

/// `CExtensionDefLightEffect`'s class name hash.
const LIGHT_EFFECT: u32 = 0x2792_2C43;

impl LightEffect {
    /// Whether the game casts shadows from it (static or moving geometry).
    pub fn casts_shadows(&self) -> bool {
        self.flags & (CAST_SHADOWS | CAST_STATIC_SHADOWS | CAST_DYNAMIC_SHADOWS) != 0
    }

    /// `IsActive`: on at an hour (0-23), unless disabled.
    pub fn active_at(&self, hour: u32) -> bool {
        self.flags & 0x8000 == 0 && (hour > 23 || (self.time_flags >> hour) & 1 == 1)
    }

    /// `RDR2Light`'s constructor.
    fn read(b: &DataBag, offset: [f32; 3]) -> Self {
        let posn = b.vec3(0x39A6_25E4);
        let [r, g, bl] = b.get_struct::<[u8; 3]>(0x5BDC_13E3); // colour
        let intensity = b.f32(0xEFCD_993D);
        let (inner, outer) = (b.f32(0x455C_3938), b.f32(0xF8D9_E344));
        let kind = match b.u8(0x1CBB_BE30) {
            2 => LightKind::Spot,
            4 => LightKind::Capsule,
            _ => LightKind::Point,
        };
        Self {
            kind,
            position: [posn[0] + offset[0], posn[1] + offset[1], posn[2] + offset[2]],
            direction: b.vec3(0x34DF_9828),
            tangent: b.vec3(0x8E6F_0BA9),
            colour: [r, g, bl].map(|c| c as f32 * intensity / 255.0),
            range: b.f32(0xCC68_06E8),
            falloff_exponent: b.f32(0x2BB3_42BA),
            falloff_bias: number(b, "falloffBias"),
            cone_inner: inner.min(outer).to_radians(),
            cone_outer: inner.max(outer).to_radians(),
            extents: b.vec3(0x2D3F_79C0).map(|e| e * 0.5),
            time_flags: b.u32(0x8609_D52C),
            flags: b.u32(0x67D2_6872),
            bone_tag: b.i16(0x29D7_F7B0) as u16,
            id: b.u32("lightId"),
            overrides: b.u32("overrideHash"),
            shadow_fade: number(b, "shadowFadeDistance"),
            corona_size: number(b, "coronaSize"),
            corona_intensity: number(b, "coronaIntensity"),
        }
    }
}

/// The flags that cast shadows (as GTA V's `LIGHTFLAG_CAST_SHADOWS`,
/// `..._STATIC_GEOM_SHADOWS` and `..._DYNAMIC_GEOM_SHADOWS`: the street
/// lamps' main lights have the last two, their small glows none).
const CAST_SHADOWS: u32 = 0x40;
const CAST_STATIC_SHADOWS: u32 = 0x80;
const CAST_DYNAMIC_SHADOWS: u32 = 0x100;

/// A number field, whatever its type in the schema (0 if missing).
fn number(b: &DataBag, name: &str) -> f32 {
    use rf_formats::formats::databag::ValueType as T;
    match b.class.field(name).map(|f| f.data_type) {
        Some(T::Float) => b.f32(name),
        Some(T::UInt8) => b.u8(name) as f32,
        Some(T::UInt16) => b.u16(name) as f32,
        Some(T::UInt32) => b.u32(name) as f32,
        Some(T::Int8) => b.i8(name) as f32,
        Some(T::Int16) => b.i16(name) as f32,
        Some(T::Int32) => b.i32(name) as f32,
        _ => 0.0,
    }
}

/// Whether an extension is a `CExtensionDefLightEffect`.
pub fn is_light_effect(extension: &DataBag) -> bool {
    extension.class_name() == LIGHT_EFFECT
}

/// The lights an entity shows: its archetype's, each replaced by the one of
/// the entity's `own` that names it, then the entity's others.
pub fn entity_lights(archetype: &[LightEffect], own: &[LightEffect]) -> Vec<LightEffect> {
    let replaced = |l: &LightEffect| *own.iter().find(|o| o.overrides != 0 && o.overrides == l.id).unwrap_or(l);
    let others = |o: &&LightEffect| o.overrides == 0 || !archetype.iter().any(|l| l.id == o.overrides);
    archetype.iter().map(replaced).chain(own.iter().filter(others).copied()).collect()
}

/// `EnsureLightInstances`: an archetype's lights (or an entity's own), from
/// its extensions.
pub fn archetype_lights(archetype: &DataBag) -> Vec<LightEffect> {
    let mut out = Vec::new();
    for ext in archetype.bags(0xF17E_7F28).into_iter().flatten().flatten() {
        if ext.class_name() != LIGHT_EFFECT {
            continue;
        }
        let offset = ext.vec3(0xD895_0703);
        for light in ext.bags(0x1057_9DF2).into_iter().flatten().flatten() {
            out.push(LightEffect::read(light, offset));
        }
    }
    out
}
