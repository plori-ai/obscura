use obscura_dom::parse_html;
use obscura_js::runtime::ObscuraJsRuntime;

fn page() -> ObscuraJsRuntime {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/");
    runtime.run_page_init();
    runtime
}

fn check(script: &str) {
    assert_eq!(page().evaluate(script).unwrap(), serde_json::json!(true));
}

// Only these fixtures simulate user edits via the private input helper.
fn check_user_edit(script: &str) {
    assert_eq!(page().evaluate_host(script).unwrap(), serde_json::json!(true));
}

#[test]
fn form_reports_first_unhandled_invalid_control() {
    check(include_str!("fixtures/form-reports-first-unhandled-invalid-control.js"));
}

#[test]
fn reflected_targets_follow_foreign_elements_through_adoption() {
    check(include_str!("fixtures/reflected-targets-follow-foreign-elements-through-adoption.js"));
}

#[test]
fn adopted_controls_keep_live_validity_and_custom_errors() {
    check(include_str!("fixtures/adopted-controls-keep-live-validity-and-custom-errors.js"));
}

#[test]
fn control_validity_distinguishes_user_edits_from_assignments() {
    check_user_edit(include_str!("fixtures/control-validity-distinguishes-user-edits-from-assignments.js"));
}

#[test]
fn media_muting_is_initialized_separately_from_default_muted() {
    check(include_str!("fixtures/media-muting-is-initialized-separately-from-default-muted.js"));
}

#[test]
fn form_associated_callbacks_follow_owner_disabledness_and_reset() {
    check(include_str!("fixtures/form-associated-callbacks-follow-owner-disabledness-and-reset.js"));
}

#[test]
fn scoped_definitions_only_upgrade_associated_elements() {
    check(include_str!("fixtures/scoped-definitions-only-upgrade-associated-elements.js"));
}

#[test]
fn input_values_follow_the_sanitization_rule_of_each_type() {
    check(include_str!("fixtures/input-values-follow-the-sanitization-rule-of-each-type.js"));
}

#[test]
fn form_reset_clears_dirty_values_and_checkedness() {
    check_user_edit(include_str!("fixtures/form-reset-clears-dirty-values-and-checkedness.js"));
}

#[test]
fn adopted_elements_keep_reflected_attributes() {
    check(include_str!("fixtures/adopted-elements-keep-reflected-attributes.js"));
}

#[test]
fn form_associated_internals_share_validity_and_form_owner() {
    check(include_str!("fixtures/form-associated-internals-share-validity-and-form-owner.js"));
}

#[test]
fn audio_factory_creates_audio_elements() {
    check(include_str!("fixtures/audio-factory-creates-audio-elements.js"));
}

#[test]
fn scoped_registries_follow_shadow_roots_and_initialize() {
    check(include_str!("fixtures/scoped-registries-follow-shadow-roots-and-initialize.js"));
}

#[test]
fn form_associated_elements_upgraded_in_place_get_their_state() {
    check(include_str!("fixtures/form-associated-elements-upgraded-in-place-get-their-state.js"));
}

#[test]
fn input_type_changes_move_the_value_between_modes() {
    check(include_str!("fixtures/input-type-changes-move-the-value-between-modes.js"));
}

#[test]
fn user_text_in_single_line_fields_turns_line_breaks_into_spaces() {
    check_user_edit(include_str!("fixtures/user-text-in-single-line-fields-turns-line-breaks-into-spaces.js"));
}

#[cfg(feature = "render")]
#[test]
fn color_inputs_serialize_css_colors_as_hex() {
    check(include_str!("fixtures/color-inputs-serialize-css-colors-as-hex.js"));
}

#[test]
fn clones_keep_input_indeterminateness() {
    check(include_str!("fixtures/clones-keep-input-indeterminateness.js"));
}

#[test]
fn option_text_strips_and_collapses_whitespace() {
    check(include_str!("fixtures/option-text-strips-and-collapses-whitespace.js"));
}

#[test]
fn autofill_names_follow_the_autofill_processing_model() {
    check(include_str!("fixtures/autofill-names-follow-the-autofill-processing-model.js"));
}

#[test]
fn element_interfaces_name_their_class() {
    check(include_str!("fixtures/element-interfaces-name-their-class.js"));
}

#[test]
fn clones_keep_a_scoped_registry() {
    check(include_str!("fixtures/clones-keep-a-scoped-registry.js"));
}

#[test]
fn value_changes_keep_the_selection_inside_the_value() {
    check(include_str!("fixtures/value-changes-keep-the-selection-inside-the-value.js"));
}

#[test]
fn attribute_names_follow_the_dom_name_rules() {
    check(include_str!("fixtures/attribute-names-follow-the-dom-name-rules.js"));
}

#[test]
fn selector_arguments_convert_to_strings() {
    check(include_str!("fixtures/selector-arguments-convert-to-strings.js"));
}

#[test]
fn token_lists_index_forward_and_keep_absent_attributes() {
    check(include_str!("fixtures/token-lists-index-forward-and-keep-absent-attributes.js"));
}

#[test]
fn value_missing_requires_a_mutable_control() {
    check(include_str!("fixtures/value-missing-requires-a-mutable-control.js"));
}

#[test]
fn adopted_elements_use_the_registry_of_their_new_document() {
    check(include_str!("fixtures/adopted-elements-use-the-registry-of-their-new-document.js"));
}
