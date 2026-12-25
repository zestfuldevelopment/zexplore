use crate::scratch::choose;
use std::path::PathBuf;

#[test]
fn exp_plat_001_the_jobs_folder_is_taken_only_if_it_is_absolute_and_there() {
    let temp = PathBuf::from("the temp folder");
    let there = std::env::temp_dir();
    assert_eq!(choose(temp.clone(), there.clone()), there);
    let file = std::env::current_exe().unwrap();
    // Empty, relative but there, missing, and a file.
    for job in [
        "".into(),
        ".".into(),
        "src".into(),
        there.join("zx-none"),
        file,
    ] {
        assert_eq!(choose(temp.clone(), job.clone()), temp, "{job:?}");
    }
}
