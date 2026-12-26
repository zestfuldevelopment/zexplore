//! Where the tests make their projects: the temp folder, but on a hosted Windows job whose temp
//! folder of the user is on another drive, the job's own temp folder. There the many small files
//! take about a third of the time, and the standalone check passed its time limit without this
//! (ZEXP-140, ZEXP-172). Other test targets include this file by its path.

use std::path::PathBuf;

/// Let freshly written files become eligible for saved stamps on Linux ext4 before indexing.
#[allow(dead_code)]
pub fn wait_for_file_stamps() {
    #[cfg(target_os = "linux")]
    std::thread::sleep(std::time::Duration::from_millis(2100));
}

pub fn dir() -> PathBuf {
    let temp = std::env::temp_dir();
    match std::env::var_os("RUNNER_TEMP").map(PathBuf::from) {
        Some(job) if cfg!(windows) && job.components().next() != temp.components().next() => {
            choose(temp, job)
        }
        _ => temp,
    }
}

/// The job's folder if it is given in full and is there, else the temp folder. An empty or relative
/// one would put the projects into the folder that the tests run in.
pub fn choose(temp: PathBuf, job: PathBuf) -> PathBuf {
    if job.is_absolute() && job.is_dir() {
        job
    } else {
        temp
    }
}
