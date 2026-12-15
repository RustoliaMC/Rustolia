use crate::chat::{Component, TranslationArg};

pub(crate) fn translated(key: &str, args: Vec<TranslationArg>) -> Component {
    let fallback = match key {
        "test_instance_block.reset_success" => "Reset succeeded for test: %s",
        "argument.resource_selector.not_found" => "No matches for selector '%s' of type '%s'",
        "chat.coordinates" => "%s, %s, %s",
        "chat.coordinates.tooltip" => "Click to teleport",
        "commands.test.batch.starting" => "Starting environment %s batch %s",
        "commands.test.clear.error.no_tests" => "Could not find any tests to clear",
        "commands.test.clear.success" => "Cleared %s structure(s)",
        "commands.test.coordinates" => "%s, %s, %s",
        "commands.test.coordinates.copy" => "Click to copy to clipboard",
        "commands.test.create.success" => "Created test setup for test %s",
        "commands.test.error.no_test_containing_pos" => {
            "Can't find a test instance that contains %s, %s, %s"
        }
        "commands.test.error.no_test_instances" => "Found no test instances",
        "commands.test.error.non_existant_test" => "Test %s could not be found",
        "commands.test.error.structure_not_found" => "Test structure %s could not be found",
        "commands.test.error.test_instance_not_found" => {
            "Test instance block entity could not be found"
        }
        "commands.test.error.test_instance_not_found.position" => {
            "Test instance block entity could not be found for test at %s, %s, %s"
        }
        "commands.test.error.too_large" => {
            "The structure size must be less than %s blocks along each axis"
        }
        "commands.test.locate.done" => "Finished locating: found %s structure(s)",
        "commands.test.locate.found" => "Found structure at: %s (distance: %s)",
        "commands.test.locate.started" => {
            "Started locating test structures. This might take a while..."
        }
        "commands.test.no_tests" => "No tests to run",
        "commands.test.relative_position" => "Position relative to %s: %s",
        "commands.test.reset.error.no_tests" => "Could not find any tests to reset",
        "commands.test.reset.success" => "Reset %s structure(s)",
        "commands.test.run.no_tests" => "No tests found",
        "commands.test.run.running" => "Running %s test(s)...",
        "commands.test.summary" => "Game Test complete! %s test(s) were run",
        "commands.test.summary.all_required_passed" => "All required tests passed :)",
        "commands.test.summary.failed" => "%s required test(s) failed :(",
        "commands.test.summary.optional_failed" => "%s optional test(s) failed",
        "test_block.error.missing" => "Test structure missing %s block",
        "test_block.error.too_many" => "Too many %s blocks",
        "test_block.mode.accept" => "Accept",
        "test_block.mode.fail" => "Fail",
        "test_block.mode.log" => "Log",
        "test_block.mode.start" => "Start",
        "test_instance.description.batch" => "Environment: %s",
        "test_instance.description.dimension" => "Dimension: %s",
        "test_instance.description.failed" => "Failed: %s",
        "test_instance.description.function" => "Function: %s",
        "test_instance.description.invalid_id" => "Invalid test ID",
        "test_instance.description.no_test" => "No such test",
        "test_instance.description.structure" => "Structure: %s",
        "test_instance.description.type" => "Type: %s",
        "test_instance.type.block_based" => "Block-Based Test",
        "test_instance.type.function" => "Built-in Function Test",
        "test.error.block_property_mismatch" => "Expected property %s to be %s: was %s",
        "test.error.block_property_missing" => {
            "Block property missing. Expected property %s to be %s"
        }
        "test.error.entity_property" => "Entity %s failed test: %s",
        "test.error.entity_property_details" => "Entity %s failed test: %s. Expected %s: was %s",
        "test.error.expected_block" => "Expected block %s: got %s",
        "test.error.expected_block_present" => "Expected block %s to be present",
        "test.error.expected_block_tag" => "Expected block in #%s: got %s",
        "test.error.expected_container_contents" => "Container should contain: %s",
        "test.error.expected_container_contents_single" => "Container should contain a single: %s",
        "test.error.expected_empty_container" => "Container should be empty",
        "test.error.expected_entity" => "Expected %s",
        "test.error.expected_entity_around" => "Expected %s to exist around %s, %s, %s",
        "test.error.expected_entity_count" => "Expected %s entities of type %s: found %s",
        "test.error.expected_entity_data" => "Expected entity data to be %s: was %s",
        "test.error.expected_entity_data_predicate" => "Entity data mismatch for %s",
        "test.error.expected_entity_effect" => "Expected %s to have effect %s %s",
        "test.error.expected_entity_having" => "Entity inventory should contain %s",
        "test.error.expected_entity_holding" => "Entity should be holding %s",
        "test.error.expected_entity_in_test" => "Expected %s to exist in test",
        "test.error.expected_entity_not_touching" => {
            "Did not expect %s touching %s, %s, %s (relative: %s, %s, %s)"
        }
        "test.error.expected_entity_touching" => {
            "Expected %s touching %s, %s, %s (relative: %s, %s, %s)"
        }
        "test.error.expected_item" => "Expected item of type %s",
        "test.error.expected_items_count" => "Expected %s items of type %s: found %s",
        "test.error.fail" => "Fail conditions met",
        "test.error.invalid_block_type" => "Unexpected block type found: %s",
        "test.error.missing_block_entity" => "Missing block entity",
        "test.error.not_a_block_item" => "Given block is not a block item",
        "test.error.position" => "%s at %s, %s, %s (relative: %s, %s, %s) on tick %s",
        "test.error.sequence.condition_already_triggered" => "Condition already triggered at %s",
        "test.error.sequence.condition_not_triggered" => "Condition not triggered",
        "test.error.sequence.invalid_tick" => "Succeeded in invalid tick: expected %s",
        "test.error.sequence.minimum_tick" => "Succeeded before expected tick: expected to wait %s",
        "test.error.sequence.not_completed" => "Test timed out before sequence completed",
        "test.error.set_biome" => "Failed to set biome for test",
        "test.error.spawn_failure" => "Failed to create entity %s",
        "test.error.state_not_equal" => "Incorrect state. Expected %s: was %s",
        "test.error.structure.failure" => "Failed to place test structure for %s",
        "test.error.tick" => "%s on tick %s",
        "test.error.ticking_without_structure" => "Ticking test before placing structure",
        "test.error.timeout.no_result" => "Didn't succeed or fail within %s ticks",
        "test.error.timeout.no_sequences_finished" => "No sequences finished within %s ticks",
        "test.error.too_many_entities" => {
            "Expected only one %s to exist around %s, %s, %s but found %s"
        }
        "test.error.unexpected_block" => "Did not expect block to be %s",
        "test.error.unexpected_entity" => "Did not expect %s to exist",
        "test.error.unexpected_item" => "Did not expect item of type %s",
        "test.error.unknown" => "Unknown internal error: %s",
        "test.error.value_not_equal" => "Expected %s to be %s: was %s",
        "test.error.value_not_in_between" => "Expected %s to be in between %s and %s: was %s",
        "test.error.wrong_block_entity" => "Wrong block entity type: %s",
        "test.player.coordinates" => "Player coordinates: [%s, %s, %s] in %s",
        "test.run.coordinates" => "Test coordinates: [%s, %s, %s] in %s",
        _ => return Component::translatable(key, args),
    };
    Component::translatable_with_fallback(key, Some(fallback.into()), args)
}
