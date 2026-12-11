use obscura_net::url_encode_query;

#[test]
fn printable_trail_bytes_and_state_changes_follow_the_query_encode_set() {
    assert_eq!(url_encode_query("一%26&x=一", "Big5", true).as_deref(), Some("%A4@%26&x=%A4@"));
    assert_eq!(url_encode_query("あいA", "iso-2022-jp", true).as_deref(), Some("%1B$B$%22$$%1B(BA"));
}
