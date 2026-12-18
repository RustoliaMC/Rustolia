use std::sync::{Arc, LazyLock};

use super::lerp::{argb_from_packed, pack_argb, rgb_from_packed};
use super::modifier::{BlendToGray, FloatWithAlpha, ModifierArgument as Argument, OperationId};
use super::registry::{
    BEES_STAY_IN_HIVE, CLOUD_COLOR, FOG_COLOR, SKY_COLOR, SKY_LIGHT_COLOR, SKY_LIGHT_FACTOR,
    SKY_LIGHT_LEVEL, STAR_BRIGHTNESS, SUNRISE_SUNSET_COLOR,
};
use super::{AttributeValue as V, EnvironmentAttributeMap, EnvironmentAttributeSystemBuilder};

pub trait WeatherAccess: Send + Sync {
    fn rain_level(&self) -> f32;
    fn thunder_level(&self) -> f32;
}

pub struct WeatherAttributes;

pub static RAIN: LazyLock<EnvironmentAttributeMap> = LazyLock::new(|| {
    weather_map(
        BlendToGray {
            brightness: 0.6,
            factor: 0.75,
        },
        BlendToGray {
            brightness: 0.24,
            factor: 0.5,
        },
        [0.5, 0.5, 0.6],
        0.3125,
    )
});

pub static THUNDER: LazyLock<EnvironmentAttributeMap> = LazyLock::new(|| {
    weather_map(
        BlendToGray {
            brightness: 0.24,
            factor: 0.94,
        },
        BlendToGray {
            brightness: 0.095,
            factor: 0.94,
        },
        [0.25, 0.25, 0.3],
        0.52734375,
    )
});

fn weather_map(
    sky: BlendToGray,
    cloud: BlendToGray,
    [red, green, blue]: [f32; 3],
    alpha: f32,
) -> EnvironmentAttributeMap {
    let color = pack_argb([red, green, blue, 1.0]);
    let sky_light_color = pack_argb([0.48, 0.48, 1.0, alpha]);
    let mut builder = EnvironmentAttributeMap::builder();
    let entries = [
        (
            &SKY_COLOR,
            OperationId::BlendToGray,
            Argument::BlendToGray(sky),
        ),
        (
            &FOG_COLOR,
            OperationId::Multiply,
            Argument::Value(V::Rgb(rgb_from_packed(color))),
        ),
        (
            &CLOUD_COLOR,
            OperationId::BlendToGray,
            Argument::BlendToGray(cloud),
        ),
        (
            &SKY_LIGHT_LEVEL,
            OperationId::AlphaBlend,
            Argument::FloatWithAlpha(FloatWithAlpha { value: 4.0, alpha }),
        ),
        (
            &SKY_LIGHT_COLOR,
            OperationId::AlphaBlend,
            Argument::Value(V::Argb(argb_from_packed(sky_light_color))),
        ),
        (
            &SKY_LIGHT_FACTOR,
            OperationId::AlphaBlend,
            Argument::FloatWithAlpha(FloatWithAlpha { value: 0.24, alpha }),
        ),
        (
            &STAR_BRIGHTNESS,
            OperationId::Override,
            Argument::Value(V::Float(0.0)),
        ),
        (
            &SUNRISE_SUNSET_COLOR,
            OperationId::Multiply,
            Argument::Value(V::Argb(argb_from_packed(color))),
        ),
        (
            &BEES_STAY_IN_HIVE,
            OperationId::Override,
            Argument::Value(V::Boolean(true)),
        ),
    ];
    for (attribute, modifier, argument) in entries {
        builder
            .modify(attribute, modifier, argument)
            .expect("built-in weather modifier type");
    }
    builder.build()
}

impl WeatherAttributes {
    pub fn add_builtin_layers(
        builder: &mut EnvironmentAttributeSystemBuilder,
        weather: Arc<dyn WeatherAccess>,
    ) {
        // The built-in rain and thunder maps affect the same attributes.
        for rain in RAIN.entries() {
            let attribute = rain.attribute();
            let thunder = THUNDER
                .get(attribute)
                .expect("thunder modifier for weather attribute");
            let weather = Arc::clone(&weather);
            builder.add_time_based_layer(attribute, move |mut result, _| {
                let thunder_level = weather.thunder_level();
                let rain_level = weather.rain_level() - thunder_level;
                if rain_level > 0.0 {
                    let rain_value = rain.apply_modifier(result.clone());
                    result = attribute
                        .attribute_type
                        .state_change_lerp(rain_level, result, rain_value);
                }
                if thunder_level > 0.0 {
                    let thunder_value = thunder.apply_modifier(result.clone());
                    result = attribute.attribute_type.state_change_lerp(
                        thunder_level,
                        result,
                        thunder_value,
                    );
                }
                result
            });
        }
    }
}
