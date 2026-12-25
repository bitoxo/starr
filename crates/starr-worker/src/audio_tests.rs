//! Measuring with shell scripts in the place of the child, and a source that
//! plays the music server. The real binary is tested in `starr-server`.

use std::collections::VecDeque;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::sync::Mutex as StdMutex;
use std::time::Instant;

use starr_audio::Analysis;

use super::*;

const RESULT: &str = r#"{"analysis":{"duration_secs":1.5,"loudness_lufs":-14.0,"tempo":null,"key":null,"features":null},"vector":null}"#;

fn analysis() -> Outcome {
    Outcome::Measured(Box::new(Sound {
        analysis: Analysis {
            duration_secs: 1.5,
            loudness_lufs: Some(-14.0),
            tempo: None,
            key: None,
            features: None,
        },
        vector: None,
    }))
}

/// One transfer: its pieces, then its end.
#[derive(Clone)]
struct Plan {
    pieces: usize,
    size: usize,
    end: End,
}

#[derive(Clone, PartialEq)]
enum End {
    Whole,
    BreaksOff,
    StandsStill,
}

/// Hands out the planned transfers one after the other.
struct Fake(StdMutex<VecDeque<Plan>>);

fn broken_off() -> AdapterError {
    AdapterError::Transient("request error".into())
}

impl AudioSource for Fake {
    type Transfer = Plan;

    fn audio(&self, _: &str) -> impl Future<Output = Result<Plan, AdapterError>> + Send {
        let plan = self.0.lock().unwrap().pop_front();
        std::future::ready(plan.ok_or(AdapterError::CredentialsInvalid))
    }

    async fn next(plan: &mut Plan) -> Result<Option<Vec<u8>>, AdapterError> {
        if plan.pieces > 0 {
            plan.pieces -= 1;
            return Ok(Some(vec![b'x'; plan.size]));
        }
        match plan.end {
            End::Whole => Ok(None),
            End::BreaksOff => Err(broken_off()),
            End::StandsStill => std::future::pending().await,
        }
    }
}

fn source(plans: &[(usize, usize, End)]) -> Fake {
    let plans = plans.iter().cloned();
    let plans = plans.map(|(pieces, size, end)| Plan { pieces, size, end });
    Fake(StdMutex::new(plans.collect()))
}

/// 4 MB: more than any pipe holds.
fn large() -> Fake {
    source(&[(64, 65_536, End::Whole)])
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("starr-audio-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn stored(&self) -> usize {
        std::fs::read_dir(self.0.join(FOLDER)).map_or(0, Iterator::count)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn analyser(dir: &TempDir, script: &str) -> AudioAnalyser {
    AudioAnalyser::for_tests(script, &dir.0)
}

async fn run(script: &str, source: &Fake) -> Outcome {
    let dir = TempDir::new();
    let outcome = analyser(&dir, script).measure(source, "id").await;
    assert_eq!(dir.stored(), 0, "a file was left behind");
    outcome
}

/// Waits until the process is gone, not only dead.
async fn gone(pid: &str) -> bool {
    for _ in 0..100 {
        let ps = std::process::Command::new("ps").args(["-p", pid]).output();
        if !ps.unwrap().status.success() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

async fn written(path: &Path) -> String {
    for _ in 0..200 {
        match std::fs::read_to_string(path) {
            Ok(text) if text.ends_with('\n') => return text.trim().to_owned(),
            _ => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    }
    panic!("the child wrote nothing");
}

#[tokio::test]
async fn a_track_is_piped_in_whole_and_the_answer_read() {
    let script = format!("[ $(wc -c) -eq 4194304 ] || exit 1; echo '{RESULT}'");
    assert_eq!(run(&script, &large()).await, analysis());
}

/// Nothing of the worker's environment, whatever it holds.
#[tokio::test]
async fn the_child_has_an_empty_environment() {
    assert!(std::env::vars().count() > 3);
    // The shell sets these itself.
    let script = format!(
        "cat >/dev/null; left=$(/usr/bin/env | /usr/bin/grep -vE '^(PWD|OLDPWD|SHLVL|_|__CF_USER_TEXT_ENCODING)='); \
         [ -z \"$left\" ] || exit 1; echo '{RESULT}'"
    );
    assert_eq!(run(&script, &large()).await, analysis());
}

#[tokio::test]
async fn every_way_to_end_has_its_outcome() {
    let refused = |reason: &str| Outcome::Unreadable(Unreadable::Refused(reason.into()));
    let crashed = || Outcome::Unreadable(Unreadable::Crashed);
    let figures = &*format!("echo '{}'", RESULT.replace(r#","vector":null"#, ""));
    let vector = r#""vector":{"vector":[1],"logits":[],"probabilities":[],"pooled":[]}"#;
    let half_a_vector = &*format!("echo '{}'", RESULT.replace(r#""vector":null"#, vector));
    let more = &*format!(
        "echo '{}'",
        RESULT.replace(r#""vector""#, r#""more":1,"vector""#)
    );
    let cases = [
        ("exit 1", Outcome::Later(Later::Failed)),
        ("exit 2", Outcome::Later(Later::Failed)),
        (
            "echo 'unreadable audio: no audio track' >&2; exit 3",
            refused("unreadable audio: no audio track"),
        ),
        ("exit 3", refused("unreadable audio")),
        ("echo 'panicked at Secret Song' >&2; exit 101", crashed()),
        ("kill -ABRT $$", crashed()),
        ("kill -SEGV $$", crashed()),
        // From outside: the OOM killer, a shutdown, Ctrl-C.
        ("kill -KILL $$", Outcome::Later(Later::Stopped)),
        ("kill -TERM $$", Outcome::Later(Later::Stopped)),
        ("kill -INT $$", Outcome::Later(Later::Stopped)),
        ("kill -QUIT $$", Outcome::Later(Later::Stopped)),
        ("kill -XCPU $$", Outcome::Later(Later::Stopped)),
        ("exit 0", Outcome::Later(Later::Failed)),
        (
            "echo '{\"duration_secs\":\"Secret Song\"}'",
            Outcome::Later(Later::Failed),
        ),
        // Figures without a word about the vector, a vector that is not
        // whole, more than was asked for.
        (figures, Outcome::Later(Later::Failed)),
        (half_a_vector, Outcome::Later(Later::Failed)),
        (more, Outcome::Later(Later::Failed)),
    ];
    for (script, expected) in cases {
        // With all input read, and with most of it still to come.
        for early in ["cat >/dev/null; ", ""] {
            let outcome = run(&format!("{early}{script}"), &large()).await;
            assert_eq!(outcome, expected, "{early}{script}");
        }
    }
}

/// The answer of a child that stops reading early counts at once, even when
/// the server sends nothing more.
#[tokio::test]
async fn a_child_that_ends_early_ends_the_download() {
    let started = Instant::now();
    let source = source(&[(1, 10, End::StandsStill)]);
    let outcome = run("exit 3", &source).await;
    assert!(matches!(outcome, Outcome::Unreadable(_)), "{outcome:?}");
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// Neither a good result of a shorter track nor the file's fault.
#[tokio::test]
async fn a_download_that_breaks_off_decides_the_outcome() {
    let good = format!("cat >/dev/null; echo '{RESULT}'");
    for script in [&*good, "cat >/dev/null; exit 3", "cat >/dev/null; exit 4"] {
        let source = source(&[(3, 100, End::BreaksOff), (3, 100, End::Whole)]);
        let outcome = run(script, &source).await;
        assert_eq!(
            outcome,
            Outcome::Later(Later::Fetch(broken_off())),
            "{script}"
        );
    }
    let nothing = source(&[]);
    let refused = Later::Fetch(AdapterError::CredentialsInvalid);
    assert_eq!(run(&good, &nothing).await, Outcome::Later(refused));
}

#[tokio::test]
async fn a_child_that_hangs_is_ended_and_reaped() {
    let dir = TempDir::new();
    let pid = dir.0.join("pid");
    let mut analyser = analyser(
        &dir,
        &format!("echo $$ >'{}'; exec sleep 60", pid.display()),
    );
    analyser.time_limit = Duration::from_secs(1);
    let outcome = analyser.measure(&large(), "id").await;
    assert_eq!(outcome, Outcome::Later(Later::TooSlow));
    assert!(gone(&written(&pid).await).await);
}

#[tokio::test]
async fn a_broken_download_ends_and_reaps_the_child() {
    let dir = TempDir::new();
    let pid = dir.0.join("pid");
    let script = format!(
        "echo $$ >'{}'; cat >/dev/null; exec sleep 60",
        pid.display()
    );
    // Larger than a pipe: it breaks off once the child is there and reads.
    let source = source(&[(64, 65_536, End::BreaksOff)]);
    let outcome = analyser(&dir, &script).measure(&source, "id").await;
    assert_eq!(outcome, Outcome::Later(Later::Fetch(broken_off())));
    assert!(gone(&written(&pid).await).await);
}

#[tokio::test]
async fn cancelling_ends_and_reaps_the_child() {
    let dir = TempDir::new();
    let pid = dir.0.join("pid");
    let analyser = analyser(
        &dir,
        &format!("echo $$ >'{}'; exec sleep 60", pid.display()),
    );
    let source = large();
    let pid = tokio::select! {
        outcome = analyser.measure(&source, "id") => panic!("{outcome:?}"),
        pid = written(&pid) => pid,
    };
    assert!(gone(&pid).await);
}

#[tokio::test]
async fn a_child_that_writes_too_much_is_ended() {
    for script in ["exec yes", "exec yes >&2"] {
        let started = Instant::now();
        assert_eq!(run(script, &large()).await, Outcome::Later(Later::Failed));
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}

/// Its reason is one short line of plain text.
#[tokio::test]
async fn the_reason_of_the_child_is_cut() {
    let script = "printf 'unreadable\\033[31m %0500d\\nsecond' 7 >&2; exit 3";
    let Outcome::Unreadable(Unreadable::Refused(reason)) = run(script, &large()).await else {
        panic!("not refused")
    };
    assert!(reason.starts_with("unreadable[31m 000"), "{reason}");
    assert_eq!(reason.len(), MAX_REASON);
}

/// A pipe gives code 4; the file gives the result.
const SEEKS: &str = "[ -f /dev/stdin ] || exit 4; [ $(wc -c) -eq 300 ] || exit 1;";

#[tokio::test]
async fn what_a_pipe_cannot_deliver_is_fetched_again_as_a_file() {
    let script = format!("{SEEKS} echo '{RESULT}'");
    let twice = || source(&[(3, 100, End::Whole), (3, 100, End::Whole)]);
    assert_eq!(run(&script, &twice()).await, analysis());

    let still = run("exit 4", &twice()).await;
    assert!(
        matches!(still, Outcome::Unreadable(Unreadable::Refused(_))),
        "{still:?}"
    );

    let breaks = source(&[(3, 100, End::Whole), (3, 100, End::BreaksOff)]);
    assert_eq!(
        run(&script, &breaks).await,
        Outcome::Later(Later::Fetch(broken_off()))
    );
}

#[tokio::test]
async fn a_second_download_that_stands_still_leaves_no_file() {
    let dir = TempDir::new();
    let mut analyser = analyser(&dir, "exit 4");
    analyser.time_limit = Duration::from_secs(1);
    let source = source(&[(3, 100, End::Whole), (3, 100, End::StandsStill)]);
    let outcome = analyser.measure(&source, "id").await;
    assert_eq!(outcome, Outcome::Later(Later::TooSlow));
    assert_eq!(dir.stored(), 0);
}

#[tokio::test]
async fn a_file_that_is_too_large_is_not_stored() {
    let dir = TempDir::new();
    let mut analyser = analyser(&dir, "exit 4");
    analyser.max_stored_file = 250;
    let source = source(&[(3, 100, End::Whole), (3, 100, End::Whole)]);
    let outcome = analyser.measure(&source, "id").await;
    assert_eq!(outcome, Outcome::Unreadable(Unreadable::TooLarge));
    assert_eq!(dir.stored(), 0);
}

#[tokio::test]
async fn nothing_is_stored_without_room_for_it() {
    let dir = TempDir::new();
    let mut analyser = analyser(&dir, "exit 4");
    analyser.keep_free = u64::MAX;
    let source = source(&[(3, 100, End::Whole), (3, 100, End::Whole)]);
    let outcome = analyser.measure(&source, "id").await;
    assert_eq!(outcome, Outcome::Later(Later::DiskFull));
}

/// The file has no name from the start, so no way to end leaves it behind.
#[tokio::test]
async fn a_temporary_file_is_private_and_already_deleted() {
    let dir = TempDir::new();
    let (_, mut file) = analyser(&dir, "").temporary_file().unwrap();
    let write = std::io::Write::write(&mut file, b"x");
    assert!(write.is_err(), "the child could write to it");
    let meta = file.metadata().unwrap();
    assert_eq!(
        (meta.permissions().mode() & 0o777, meta.nlink()),
        (0o600, 0)
    );
    let folder = std::fs::metadata(dir.0.join(FOLDER)).unwrap();
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);
    assert_eq!(dir.stored(), 0);
}

/// Left by a crash between creating a file and deleting its name.
#[tokio::test]
async fn leftovers_are_removed_by_the_next_run_and_nothing_else() {
    let dir = TempDir::new();
    let folder = dir.0.join(FOLDER);
    std::fs::create_dir(&folder).unwrap();
    let leftover = folder.join(format!("{}.audio", uuid::Uuid::new_v4()));
    for path in [
        &leftover,
        &folder.join("notes.txt"),
        &dir.0.join("starr.db"),
    ] {
        std::fs::write(path, "x").unwrap();
    }
    analyser(&dir, "exit 3").measure(&large(), "id").await;
    assert!(!leftover.exists());
    assert!(folder.join("notes.txt").exists() && dir.0.join("starr.db").exists());
}

#[tokio::test]
async fn one_track_at_a_time() {
    let dir = TempDir::new();
    let lock = dir.0.join("lock");
    let lock = lock.display();
    let script = format!(
        "cat >/dev/null; mkdir '{lock}' || exit 1; sleep 0.3; rmdir '{lock}'; echo '{RESULT}'"
    );
    let analyser = analyser(&dir, &script);
    let sources = [large(), large(), large()];
    let outcomes = tokio::join!(
        analyser.measure(&sources[0], "a"),
        analyser.measure(&sources[1], "b"),
        analyser.measure(&sources[2], "c"),
    );
    assert_eq!(outcomes, (analysis(), analysis(), analysis()));
}

#[tokio::test]
async fn a_program_that_is_not_there_is_no_fault_of_the_file() {
    let dir = TempDir::new();
    let analyser = AudioAnalyser::new(dir.0.join("nothing"), &dir.0);
    let outcome = analyser.measure(&large(), "id").await;
    assert_eq!(outcome, Outcome::Later(Later::Start(ErrorKind::NotFound)));
}

#[tokio::test]
async fn the_child_has_the_lowest_priority() {
    let script =
        format!("cat >/dev/null; [ $(ps -o nice= -p $$) -eq 19 ] || exit 1; echo '{RESULT}'");
    assert_eq!(run(&script, &large()).await, analysis());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn on_linux_memory_is_limited_and_the_child_goes_first() {
    let script = format!(
        "cat >/dev/null; [ $(ulimit -v) -eq {} ] && [ $(ulimit -Hv) -eq {} ] || exit 1; \
         [ $(ulimit -c) -eq 0 ] && [ $(ulimit -t) -eq {} ] || exit 1; \
         [ $(cat /proc/self/oom_score_adj) -eq 1000 ] || exit 1; echo '{RESULT}'",
        MEMORY_LIMIT / 1024,
        MEMORY_LIMIT / 1024,
        TIME_LIMIT.as_secs(),
    );
    assert_eq!(run(&script, &large()).await, analysis());
}
