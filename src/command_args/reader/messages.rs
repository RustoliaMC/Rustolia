//! English messages for vanilla translation keys and Brigadier exceptions.

pub(super) fn render(key: &str, arguments: &[String]) -> String {
    let template = match key {
        "argument.anchor.invalid" => "Invalid entity anchor position %s",
        "argument.angle.incomplete" => "Incomplete (expected 1 angle)",
        "argument.angle.invalid" => "Invalid angle",
        "argument.block.id.invalid" => "Unknown block type '%s'",
        "argument.block.property.duplicate" => "Property '%s' can only be set once for block %s",
        "argument.block.property.invalid" => "Block %s does not accept '%s' for %s property",
        "argument.block.property.novalue" => "Expected value for property '%s' on block %s",
        "argument.block.property.unclosed" => "Expected closing ] for block state properties",
        "argument.block.property.unknown" => "Block %s does not have property '%s'",
        "argument.block.tag.disallowed" => "Tags aren't allowed here; only actual blocks are",
        "argument.color.invalid" => "Unknown color '%s'",
        "argument.component.invalid" => "Invalid chat component: %s",
        "argument.criteria.invalid" => "Unknown criterion '%s'",
        "argument.dimension.invalid" => "Unknown dimension '%s'",
        "argument.entity.notfound.entity" => "No entity was found",
        "argument.entity.options.unterminated" => "Expected end of options",
        "argument.entity.selector.missing" => "Missing selector type",
        "argument.entity.selector.not_allowed" => "Selector not allowed",
        "argument.entity.selector.unknown" => "Unknown selector type '%s'",
        "argument.entity.toomany" => {
            "Only one entity is allowed, but the provided selector allows more than one"
        }
        "argument.enum.invalid" => "Invalid value '%s'",
        "argument.hexcolor.invalid" => "Invalid hex color code '%s'",
        "argument.id.invalid" => "Invalid ID",
        "argument.item.id.invalid" => "Unknown item '%s'",
        "argument.nbt.expected.compound" => "Expected compound tag",
        "argument.nbt.invalid" => "%s",
        "argument.pos.missing.double" => "Expected a coordinate",
        "argument.pos.missing.int" => "Expected a block position",
        "argument.pos.mixed" => {
            "Cannot mix world and local coordinates (everything must either use ^ or not)"
        }
        "argument.pos.outofbounds" => "That position is outside the allowed boundaries",
        "argument.pos.outofworld" => "That position is out of this world!",
        "argument.pos.unloaded" => "That position is not loaded",
        "argument.pos2d.incomplete" => "Incomplete (expected 2 coordinates)",
        "argument.pos3d.incomplete" => "Incomplete (expected 3 coordinates)",
        "argument.resource.invalid_type" => "Element '%s' has wrong type '%s' (expected '%s')",
        "argument.resource.not_found" => "Can't find element '%s' of type '%s'",
        "argument.resource_or_id.failed_to_parse" => "Failed to parse structure: %s",
        "argument.resource_or_id.no_such_element" => "Can't find element '%s' in registry '%s'",
        "argument.resource_selector.not_found" => "No matches for selector '%s' of type '%s'",
        "argument.resource_tag.not_found" => "Can't find tag '%s' of type '%s'",
        "argument.rotation.incomplete" => "Incomplete (expected 2 coordinates)",
        "argument.scoreHolder.empty" => "No relevant score holders could be found",
        "argument.scoreboardDisplaySlot.invalid" => "Unknown display slot '%s'",
        "argument.style.invalid" => "Invalid style: %s",
        "argument.time.invalid_unit" => "Invalid unit",
        "argument.time.tick_count_too_low" => "The tick count must not be less than %s: found %s",
        "argument.uuid.invalid" => "Invalid UUID",
        "argument.waypoint.invalid" => "Selected entity is not a waypoint",
        "arguments.block.tag.unknown" => "Unknown block tag '%s'",
        "arguments.function.tag.unknown" => "Unknown function tag '%s'",
        "arguments.function.unknown" => "Unknown function %s",
        "arguments.item.component.malformed" => "Malformed '%s' component: '%s'",
        "arguments.item.component.unknown" => "Unknown item component '%s'",
        "arguments.item.predicate.malformed" => "Malformed '%s' predicate: '%s'",
        "arguments.item.predicate.unknown" => "Unknown item predicate '%s'",
        "arguments.item.tag.unknown" => "Unknown item tag '%s'",
        "arguments.objective.notFound" => "Unknown scoreboard objective '%s'",
        "arguments.objective.readonly" => "Scoreboard objective '%s' is read-only",
        "arguments.operation.div0" => "Cannot divide by zero",
        "arguments.operation.invalid" => "Invalid operation",
        "arguments.swizzle.invalid" => "Invalid swizzle: expected combination of 'x', 'y' and 'z'",
        "reader.dispatcher_parse" => "Could not parse command: %s",
        "reader.expected_bool" => "Expected bool",
        "reader.expected_double" => "Expected double",
        "reader.expected_end" => "Unclosed quoted string",
        "reader.expected_float" => "Expected float",
        "reader.expected_int" => "Expected integer",
        "reader.expected_long" => "Expected long",
        "reader.expected_start" => "Expected quote to start a string",
        "reader.expected_symbol" => "Expected '%s'",
        "reader.invalid_bool" => "Invalid bool, expected true or false but found '%s'",
        "reader.invalid_double" => "Invalid double '%s'",
        "reader.invalid_escape" => "Invalid escape sequence '%s' in quoted string",
        "reader.invalid_float" => "Invalid float '%s'",
        "reader.invalid_int" => "Invalid integer '%s'",
        "reader.invalid_long" => "Invalid long '%s'",
        "reader.literal_incorrect" => "Expected literal %s",
        "slot.only_single_allowed" => "Only single slots allowed: got '%s'",
        "slot.unknown" => "Unknown slot '%s'",
        "team.notFound" => "Unknown team '%s'",
        _ => return key.to_owned(),
    };
    let mut message = String::new();
    let mut next = 0;
    let mut rest = template;
    while let Some((prefix, suffix)) = rest.split_once('%') {
        message.push_str(prefix);
        if let Some(suffix) = suffix.strip_prefix('%') {
            message.push('%');
            rest = suffix;
        } else if let Some(suffix) = suffix.strip_prefix('s') {
            if let Some(argument) = arguments.get(next) {
                message.push_str(argument);
            }
            next += 1;
            rest = suffix;
        } else if let Some((position, suffix)) = suffix.split_once("$s") {
            if let Ok(index) = position.parse::<usize>() {
                if let Some(argument) = index.checked_sub(1).and_then(|index| arguments.get(index))
                {
                    message.push_str(argument);
                }
                rest = suffix;
            } else {
                message.push('%');
                rest = suffix;
            }
        } else {
            message.push('%');
            rest = suffix;
        }
    }
    message.push_str(rest);
    message
}
