#[allow(dead_code)]
mod current_io;
mod current_vectors;
mod native_adapter;

#[test]
fn generated_controller_matches_current_vectors() {
    let count =
        current_vectors::verify(include_str!("current_vectors.csv"), native_adapter::step).unwrap();
    assert_eq!(count, 8);
}
