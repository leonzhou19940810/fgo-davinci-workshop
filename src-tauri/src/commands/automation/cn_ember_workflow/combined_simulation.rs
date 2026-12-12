use super::profile_path;
use crate::storage::{read_json_or_default, write_json_atomic};
#[test]
fn profile_workflow_receipts_are_isolated() {
    let root = tempfile::tempdir().unwrap();
    let first = profile_path(&root.path().join("profile-a"));
    let second = profile_path(&root.path().join("profile-b"));
    write_json_atomic(&first, &Some("first-target"), "test").unwrap();
    write_json_atomic(&second, &Some("second-target"), "test").unwrap();
    assert_eq!(
        read_json_or_default::<Option<String>>(&first, "test")
            .unwrap()
            .as_deref(),
        Some("first-target")
    );
    assert_eq!(
        read_json_or_default::<Option<String>>(&second, "test")
            .unwrap()
            .as_deref(),
        Some("second-target")
    );
}
