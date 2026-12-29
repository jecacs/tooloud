use std::{
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
    path::PathBuf,
    sync::Barrier,
    thread,
};

use super::*;
use crate::score_export::model::{Folder, Format};

const BYTES: &[u8] = b"verified local output";
const WINNER: &[u8] = b"an independent earlier output";
const OP: &str = "first approved operation";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let mut random = [0; 16];
        getrandom::fill(&mut random).unwrap();
        let temp = std::env::temp_dir().canonicalize().unwrap();
        let root = temp.join(format!(
            "too-loud-export-{:032x}",
            u128::from_be_bytes(random)
        ));
        private_dir(&root);
        Self(root)
    }

    fn preview(&self) -> (PathBuf, Destination) {
        let path = self.0.join("exports");
        private_dir(&path);
        (path.clone(), Destination::Preview(path))
    }

    fn home(&self) -> (PathBuf, Destination) {
        let home = self.0.join("home");
        private_dir(&home);
        (home.clone(), Destination::Home(home))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn private_dir(path: &Path) {
    fs::DirBuilder::new().mode(0o700).create(path).unwrap();
}

fn name() -> FileName {
    FileName::new("Élan 2_B-a", Format::Midi).unwrap()
}

fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn stage_at(directory: &Path) -> PathBuf {
    let stages = names(directory)
        .into_iter()
        .filter(|name| name.starts_with('.'))
        .collect::<Vec<_>>();
    assert_eq!(stages.len(), 1);
    directory.join(&stages[0])
}

fn fault() -> io::Error {
    io::ErrorKind::Other.into()
}

fn at(
    destination: &Destination,
    binding: &Binding,
    projects: Option<&Path>,
    point: Point,
    run: impl FnOnce() -> io::Result<()>,
) -> Result<(), Error> {
    let mut run = Some(run);
    let result = destination.publish_with(
        binding,
        projects,
        Output {
            name: &name(),
            operation: OP,
            bytes: BYTES,
        },
        |current| {
            if point == current {
                run.take().unwrap()()?;
            }
            Ok(())
        },
        File::write_all,
    );
    assert!(run.is_none());
    result
}

#[test]
fn file_stems_are_unchanged_and_bounded_in_utf8_bytes() {
    assert_eq!(name().as_str(), "Élan 2_B-a.mid");
    assert_eq!(
        FileName::new("東京 2", Format::MusicXml).unwrap().as_str(),
        "東京 2.musicxml"
    );
    for stem in [
        "",
        "_x",
        "x_",
        "-x",
        "x-",
        " x",
        "x ",
        "x.y",
        "../z",
        "a/b",
        "a\\b",
        "x\0y",
        "x\ny",
        "x\u{00a0}y",
        "a\u{0301}",
    ] {
        assert_eq!(FileName::new(stem, Format::Midi), None);
    }
    let exact = "é".repeat(40);
    assert_eq!(
        FileName::new(&exact, Format::Midi).unwrap().as_str(),
        format!("{exact}.mid")
    );
    assert_eq!(FileName::new(&(exact + "z"), Format::Midi), None);
}

#[test]
fn native_review_creates_nothing_and_write_creates_only_private_exact_output() {
    let scratch = Scratch::new();
    let (home, destination) = scratch.home();
    let projects = home.join("data").join("projects");
    let output = home.join("Too Loud Exports");
    #[cfg(target_os = "macos")]
    private_dir(&output);
    assert!(matches!(destination.folder(), Folder::HomeExports));
    let binding = destination.review(Some(&projects)).unwrap();
    assert_eq!(binding.directory.is_some(), cfg!(target_os = "macos"));
    assert!(!output.join(name().as_str()).exists());
    at(
        &destination,
        &binding,
        Some(&projects),
        Point::ParentSync,
        || {
            assert!(names(&output).is_empty());
            Ok(())
        },
    )
    .unwrap();
    assert!(!projects.exists());
    assert_eq!(names(&output), [name().as_str()]);
    assert_eq!(output.metadata().unwrap().mode() & 0o7777, 0o700);
    let published = output.join(name().as_str());
    assert_eq!(fs::read(&published).unwrap(), BYTES);
    let metadata = published.symlink_metadata().unwrap();
    assert!(metadata.is_file());
    assert_eq!(metadata.mode() & 0o7777, 0o600);
    assert_eq!(metadata.uid(), geteuid().as_raw());
    assert_eq!(metadata.nlink(), 1);
}

#[test]
fn unconfigured_or_unsafe_paths_are_read_only() {
    let scratch = Scratch::new();
    assert_eq!(
        Destination::Preview("relative".into()).review(None),
        Err(Error::Unavailable)
    );
    assert_eq!(
        Destination::Preview("".into()).review(None),
        Err(Error::Unavailable)
    );
    assert_eq!(
        Destination::Home(scratch.0.join("missing")).review(None),
        Err(Error::Unavailable)
    );
    let absent = scratch.0.join("not yet created");
    assert_eq!(
        Destination::Preview(absent.clone()).review(None),
        Err(Error::Unavailable)
    );
    assert!(!absent.exists());

    let (home, destination) = scratch.home();
    let output = home.join("Too Loud Exports");
    let foreign = scratch.0.join("foreign");
    private_dir(&foreign);
    symlink(&foreign, &output).unwrap();
    assert_eq!(destination.review(None), Err(Error::Unavailable));
    assert!(output.symlink_metadata().unwrap().is_symlink());
    assert!(names(&foreign).is_empty());
    fs::remove_file(&output).unwrap();
    fs::write(&output, WINNER).unwrap();
    assert_eq!(destination.review(None), Err(Error::Unavailable));
    assert_eq!(fs::read(&output).unwrap(), WINNER);
    fs::remove_file(&output).unwrap();

    fs::set_permissions(&home, fs::Permissions::from_mode(0o770)).unwrap();
    assert_eq!(destination.review(None), Err(Error::Unavailable));
    let (preview, destination) = scratch.preview();
    assert!(matches!(destination.folder(), Folder::PreviewExports));
    fs::set_permissions(&preview, fs::Permissions::from_mode(0o750)).unwrap();
    assert_eq!(destination.review(None), Err(Error::Unavailable));
    let alias = scratch.0.join("alias");
    symlink(&scratch.0, &alias).unwrap();
    assert_eq!(
        Destination::Preview(alias.join("exports")).review(None),
        Err(Error::Unavailable)
    );
    assert_eq!(
        Destination::Preview(alias).review(None),
        Err(Error::Unavailable)
    );
    assert!(names(&preview).is_empty());
}

#[test]
fn disjointness_checks_existing_ancestors_and_aliases_without_provisioning() {
    let scratch = Scratch::new();
    let (path, preview) = scratch.preview();
    let alias = scratch.0.join("alias");
    symlink(&path, &alias).unwrap();
    for projects in [
        &path,
        &scratch.0,
        &alias,
        &alias.join("nested/projects"),
        &path.join("nested/projects"),
    ] {
        assert_eq!(preview.review(Some(projects)), Err(Error::Unavailable));
    }
    let broken = scratch.0.join("broken");
    symlink(scratch.0.join("absent"), &broken).unwrap();
    assert_eq!(
        preview.review(Some(&broken.join("old/projects"))),
        Err(Error::Unavailable)
    );
    let free = scratch.0.join("sibling/projects");
    assert!(preview.review(Some(&free)).is_ok());
    assert!(!free.parent().unwrap().exists());

    let (home, native) = scratch.home();
    let alias = scratch.0.join("home alias");
    symlink(&home, &alias).unwrap();
    let native_aliases = [
        home.clone(),
        home.join("Too Loud Exports"),
        alias.join("Too Loud Exports/projects"),
    ];
    #[cfg(target_os = "linux")]
    {
        for projects in &native_aliases {
            assert_eq!(native.review(Some(projects)), Err(Error::Unavailable));
        }
        assert_eq!(
            native.review(Some(&alias.join("TOO LOUD EXPORTS/projects"))),
            Err(Error::Unavailable)
        );
        assert!(names(&home).is_empty());
    }
    let output = home.join("Too Loud Exports");
    private_dir(&output);
    for projects in native_aliases {
        assert_eq!(native.review(Some(&projects)), Err(Error::Unavailable));
    }
    let separate = home.join("data/projects");
    assert!(native.review(Some(&separate)).is_ok());
    assert!(!separate.parent().unwrap().exists());
    assert!(names(&output).is_empty());
}

#[test]
fn project_path_is_rechecked_before_and_after_placement() {
    for (point, outcome) in [
        (Point::BeforeLink, Error::Stale),
        (Point::AfterLink, Error::Unknown),
    ] {
        let scratch = Scratch::new();
        let (output, destination) = scratch.preview();
        let projects = scratch.0.join("projects");
        let sibling = scratch.0.join("separate");
        private_dir(&sibling);
        symlink(&sibling, &projects).unwrap();
        let binding = destination.review(Some(&projects)).unwrap();
        assert_eq!(
            at(&destination, &binding, Some(&projects), point, || {
                fs::remove_file(&projects)?;
                symlink(&output, &projects)
            }),
            Err(outcome)
        );
        if point == Point::BeforeLink {
            assert!(names(&output).is_empty());
        } else {
            assert_eq!(names(&output), [name().as_str()]);
            assert_eq!(fs::read(output.join(name().as_str())).unwrap(), BYTES);
        }
        assert!(names(&sibling).is_empty());
    }
}

#[test]
fn a_folder_appearing_or_changing_after_review_requires_fresh_approval() {
    let scratch = Scratch::new();
    let (home, destination) = scratch.home();
    #[cfg(target_os = "linux")]
    let missing = destination.review(None).unwrap();
    let folder = home.join("Too Loud Exports");
    private_dir(&folder);
    #[cfg(target_os = "linux")]
    assert_eq!(
        destination.publish(&missing, None, &name(), OP, BYTES),
        Err(Error::Stale)
    );
    let reviewed = destination.review(None).unwrap();
    let original = home.join("original");
    fs::rename(&folder, &original).unwrap();
    private_dir(&folder);
    assert_eq!(
        destination.publish(&reviewed, None, &name(), OP, BYTES),
        Err(Error::Stale)
    );
    assert!(names(&folder).is_empty());
    assert!(names(&original).is_empty());
}

#[test]
fn removing_and_recreating_an_approved_leaf_cannot_reuse_its_pinned_identity() {
    let scratch = Scratch::new();
    let (path, destination) = scratch.preview();
    let original = destination.review(None).unwrap();
    let live_inode = original
        .directory
        .as_ref()
        .unwrap()
        .metadata()
        .unwrap()
        .ino();
    fs::remove_dir(&path).unwrap();
    private_dir(&path);
    assert_ne!(path.metadata().unwrap().ino(), live_inode);
    assert_eq!(
        original
            .directory
            .as_ref()
            .unwrap()
            .metadata()
            .unwrap()
            .ino(),
        live_inode
    );
    assert_eq!(
        destination.publish(&original, None, &name(), OP, BYTES),
        Err(Error::Stale)
    );
    assert!(names(&path).is_empty());
}

#[test]
fn native_home_sync_failure_does_not_stage_and_new_review_syncs_again() {
    let scratch = Scratch::new();
    let (home, destination) = scratch.home();
    let folder = home.join("Too Loud Exports");
    #[cfg(target_os = "macos")]
    private_dir(&folder);
    let binding = destination.review(None).unwrap();
    assert_eq!(
        at(&destination, &binding, None, Point::ParentSync, || Err(
            fault()
        )),
        Err(Error::Failed)
    );
    assert!(names(&folder).is_empty());
    let existing = destination.review(None).unwrap();
    assert!(existing.directory.is_some());
    assert_eq!(
        at(&destination, &existing, None, Point::ParentSync, || Err(
            fault()
        )),
        Err(Error::Failed)
    );
    assert!(names(&folder).is_empty());
    destination
        .publish(&existing, None, &name(), OP, BYTES)
        .unwrap();
    assert_eq!(fs::read(folder.join(name().as_str())).unwrap(), BYTES);
}

#[test]
fn renamed_directory_is_never_used_as_proof_of_displayed_placement() {
    for (point, outcome) in [
        (Point::DirectoryOpened, Error::Stale),
        (Point::BeforeLink, Error::Stale),
        (Point::AfterLink, Error::Unknown),
        (Point::FinalCheck, Error::Unknown),
    ] {
        let scratch = Scratch::new();
        let (path, destination) = scratch.preview();
        let binding = destination.review(None).unwrap();
        let renamed = scratch.0.join("renamed directory");
        assert_eq!(
            at(&destination, &binding, None, point, || {
                fs::rename(&path, &renamed)?;
                private_dir(&path);
                fs::write(path.join("earlier"), WINNER)
            }),
            Err(outcome)
        );
        assert_eq!(names(&path), ["earlier"]);
        assert_eq!(fs::read(path.join("earlier")).unwrap(), WINNER);
        if outcome == Error::Stale {
            assert!(names(&renamed).is_empty());
        } else {
            assert_eq!(names(&renamed), [name().as_str()]);
            assert_eq!(fs::read(renamed.join(name().as_str())).unwrap(), BYTES);
        }
    }
}

#[test]
fn parent_swap_is_stale_even_when_the_approved_leaf_moves_back() {
    let scratch = Scratch::new();
    let (home, destination) = scratch.home();
    let folder = home.join("Too Loud Exports");
    private_dir(&folder);
    let binding = destination.review(None).unwrap();
    let old_home = scratch.0.join("old home");
    assert_eq!(
        at(&destination, &binding, None, Point::DirectoryOpened, || {
            fs::rename(&home, &old_home)?;
            private_dir(&home);
            fs::rename(old_home.join("Too Loud Exports"), &folder)
        }),
        Err(Error::Stale)
    );
    let current = destination.review(None).unwrap();
    assert_eq!(binding.identities.directory, current.identities.directory);
    assert_ne!(binding.identities.parent, current.identities.parent);
    assert!(names(&folder).is_empty());
}

#[test]
fn existing_target_and_late_symlink_win_without_replacement() {
    let scratch = Scratch::new();
    let (folder, destination) = scratch.preview();
    let binding = destination.review(None).unwrap();
    let earlier = scratch.0.join("earlier");
    fs::write(&earlier, WINNER).unwrap();
    let target = folder.join(name().as_str());
    fs::write(&target, WINNER).unwrap();
    assert_eq!(
        destination.publish(&binding, None, &name(), OP, BYTES),
        Err(Error::Collision)
    );
    assert_eq!(fs::read(&target).unwrap(), WINNER);
    fs::remove_file(&target).unwrap();
    symlink(&earlier, &target).unwrap();
    assert_eq!(
        destination.publish(&binding, None, &name(), OP, BYTES),
        Err(Error::Collision)
    );
    assert_eq!(target.read_link().unwrap(), earlier);
    fs::remove_file(&target).unwrap();
    assert_eq!(
        at(&destination, &binding, None, Point::BeforeLink, || symlink(
            &earlier, &target
        )),
        Err(Error::Collision)
    );
    assert_eq!(names(&folder), [name().as_str()]);
    assert_eq!(target.read_link().unwrap(), earlier);
    assert_eq!(fs::read(&earlier).unwrap(), WINNER);
}

#[test]
fn two_publishers_race_without_overwrite_or_residual_stages() {
    let scratch = Scratch::new();
    let (folder, destination) = scratch.preview();
    let binding = destination.review(None).unwrap();
    let name = name();
    let arrive = Barrier::new(2);
    let race = |operation, bytes| {
        destination.publish_with(
            &binding,
            None,
            Output {
                name: &name,
                operation,
                bytes,
            },
            |point| {
                if point == Point::BeforeLink {
                    arrive.wait();
                }
                Ok(())
            },
            File::write_all,
        )
    };
    let (first, second) = thread::scope(|scope| {
        let peer = scope.spawn(|| race("second owner", WINNER));
        (race(OP, BYTES), peer.join().unwrap())
    });
    let winner = match (first, second) {
        (Ok(()), Err(Error::Collision)) => BYTES,
        (Err(Error::Collision), Ok(())) => WINNER,
        result => panic!("expected one successful placement and one collision, got {result:?}"),
    };
    assert_eq!(fs::read(folder.join(name.as_str())).unwrap(), winner);
    assert_eq!(names(&folder), [name.as_str()]);
}

#[test]
fn an_existing_stage_is_not_opened_or_removed() {
    let scratch = Scratch::new();
    let (folder, destination) = scratch.preview();
    let binding = destination.review(None).unwrap();
    let stage = Stage::create(&File::open(&folder).unwrap(), OP)
        .unwrap()
        .name;
    let stage = folder.join(stage);
    fs::write(&stage, WINNER).unwrap();
    assert_eq!(
        destination.publish(&binding, None, &name(), OP, BYTES),
        Err(Error::Failed)
    );
    assert_eq!(fs::read(&stage).unwrap(), WINNER);
    fs::remove_file(&stage).unwrap();
    let foreign = scratch.0.join("foreign");
    fs::write(&foreign, WINNER).unwrap();
    symlink(&foreign, &stage).unwrap();
    assert_eq!(
        destination.publish(&binding, None, &name(), OP, BYTES),
        Err(Error::Failed)
    );
    assert_eq!(stage.read_link().unwrap(), foreign);
    assert_eq!(fs::read(foreign).unwrap(), WINNER);
    assert!(!folder.join(name().as_str()).exists());
}

#[test]
fn substituted_stage_is_never_linked_or_removed() {
    let scratch = Scratch::new();
    let (folder, destination) = scratch.preview();
    let binding = destination.review(None).unwrap();
    let foreign = scratch.0.join("foreign");
    fs::write(&foreign, WINNER).unwrap();
    let original = scratch.0.join("moved stage");
    assert_eq!(
        at(&destination, &binding, None, Point::BeforeLink, || {
            let stage = stage_at(&folder);
            fs::rename(&stage, &original)?;
            symlink(&foreign, stage)
        }),
        Err(Error::Failed)
    );
    assert_eq!(stage_at(&folder).read_link().unwrap(), foreign);
    assert_eq!(fs::read(&original).unwrap(), BYTES);
    assert_eq!(fs::read(&foreign).unwrap(), WINNER);
    assert!(!folder.join(name().as_str()).exists());
}

#[test]
fn substitution_after_link_preserves_the_final_file_and_foreign_stage() {
    let scratch = Scratch::new();
    let (folder, destination) = scratch.preview();
    let binding = destination.review(None).unwrap();
    let original = scratch.0.join("moved stage");
    assert_eq!(
        at(&destination, &binding, None, Point::AfterLink, || {
            let stage = stage_at(&folder);
            fs::rename(&stage, &original)?;
            fs::write(stage, WINNER)
        }),
        Err(Error::Unknown)
    );
    assert_eq!(fs::read(stage_at(&folder)).unwrap(), WINNER);
    assert_eq!(fs::read(&original).unwrap(), BYTES);
    assert_eq!(fs::read(folder.join(name().as_str())).unwrap(), BYTES);
}

#[test]
fn short_failed_and_extra_writes_are_refused_and_cleaned() {
    let scratch = Scratch::new();
    let (folder, destination) = scratch.preview();
    let binding = destination.review(None).unwrap();
    let attempt = |write: fn(&mut File, &[u8]) -> io::Result<()>| {
        destination.publish_with(
            &binding,
            None,
            Output {
                name: &name(),
                operation: OP,
                bytes: BYTES,
            },
            |_| Ok(()),
            write,
        )
    };
    assert_eq!(
        attempt(|file, expected| file.write_all(&expected[..expected.len() - 1])),
        Err(Error::Failed)
    );
    assert!(names(&folder).is_empty());
    assert_eq!(
        attempt(|file, expected| {
            file.write_all(&expected[..2])?;
            Err(io::ErrorKind::WriteZero.into())
        }),
        Err(Error::Failed)
    );
    assert!(names(&folder).is_empty());
    assert_eq!(
        attempt(|file, expected| {
            file.write_all(expected)?;
            file.write_all(&[0])
        }),
        Err(Error::Failed)
    );
    assert!(names(&folder).is_empty());
}

#[test]
fn readback_mismatch_and_pre_sync_failure_leave_no_file_or_stage() {
    let scratch = Scratch::new();
    let (folder, destination) = scratch.preview();
    let binding = destination.review(None).unwrap();
    assert_eq!(
        at(&destination, &binding, None, Point::StageSync, || {
            assert_eq!(fs::read(stage_at(&folder)).unwrap(), BYTES);
            Err(fault())
        }),
        Err(Error::Failed)
    );
    assert!(names(&folder).is_empty());
    assert_eq!(
        at(&destination, &binding, None, Point::StageReadback, || {
            fs::write(stage_at(&folder), vec![0; BYTES.len()])
        }),
        Err(Error::Failed)
    );
    assert!(names(&folder).is_empty());
}

#[test]
fn failures_after_possible_placement_preserve_the_final_file() {
    for point in [Point::AfterLink, Point::DirectorySync, Point::FinalCheck] {
        let scratch = Scratch::new();
        let (folder, destination) = scratch.preview();
        let binding = destination.review(None).unwrap();
        let target = folder.join(name().as_str());
        assert_eq!(
            at(&destination, &binding, None, point, || {
                assert_eq!(fs::read(&target).unwrap(), BYTES);
                Err(fault())
            }),
            Err(Error::Unknown)
        );
        assert_eq!(names(&folder), [name().as_str()]);
        assert_eq!(fs::read(&target).unwrap(), BYTES);
    }
}

#[test]
fn final_content_or_inode_mismatch_is_unknown_and_preserved() {
    let scratch = Scratch::new();
    let (folder, destination) = scratch.preview();
    let binding = destination.review(None).unwrap();
    let target = folder.join(name().as_str());
    assert_eq!(
        at(&destination, &binding, None, Point::FinalCheck, || {
            fs::write(&target, WINNER)
        }),
        Err(Error::Unknown)
    );
    assert_eq!(fs::read(&target).unwrap(), WINNER);
    fs::remove_file(&target).unwrap();

    let moved = scratch.0.join("moved output");
    let foreign = scratch.0.join("foreign");
    fs::write(&foreign, WINNER).unwrap();
    assert_eq!(
        at(&destination, &binding, None, Point::AfterLink, || {
            fs::rename(&target, &moved)?;
            symlink(&foreign, &target)
        }),
        Err(Error::Unknown)
    );
    assert_eq!(target.read_link().unwrap(), foreign);
    assert_eq!(fs::read(&moved).unwrap(), BYTES);
    assert_eq!(fs::read(&foreign).unwrap(), WINNER);
    assert_eq!(names(&folder), [name().as_str()]);
}

#[cfg(target_os = "linux")]
#[test]
fn native_creation_requires_one_readable_valid_umask() {
    for allowed in ["Umask:\t0000\n", "Name:\ttest\nUmask:\t0077\n"] {
        assert_eq!(verify_umask(Ok(allowed.to_owned())), Ok(()));
    }
    for denied in [
        "",
        "Name:\ttest\n",
        "Umask:\t077\n",
        "Umask:\t0787\n",
        "Umask:\t+077\n",
        "Umask:\t1000\n",
        "Umask:\t0077\nUmask:\t0077\n",
        "Umask:\t0377\n",
        "Umask:\t0777\n",
    ] {
        assert_eq!(
            verify_umask(Ok(denied.to_owned())),
            Err(Error::NeedsPrivateFolder)
        );
    }
    for error in [
        io::ErrorKind::NotFound,
        io::ErrorKind::PermissionDenied,
        io::ErrorKind::InvalidData,
    ] {
        assert_eq!(
            verify_umask(Err(error.into())),
            Err(Error::NeedsPrivateFolder)
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn native_creation_checks_child_umask_and_preserves_existing_folders() {
    const FIXTURE: &str = "TOO_LOUD_STORAGE_UMASK_FIXTURE";
    if let Some(fixture) = std::env::var_os(FIXTURE) {
        let fixture = PathBuf::from(fixture);
        assert!(fixture.starts_with(std::env::temp_dir().canonicalize().unwrap()));
        assert!(
            fixture
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .as_encoded_bytes()
                .starts_with(b"too-loud-export-")
        );
        check_inherited_umask(&fixture);
        return;
    }

    let scratch = Scratch::new();
    let test_module = module_path!().split_once("::").unwrap().1;
    let test_name =
        format!("{test_module}::native_creation_checks_child_umask_and_preserves_existing_folders");
    for mask in ["0077", "0377", "0777"] {
        let fixture = scratch.0.join(mask);
        private_dir(&fixture);
        private_dir(&fixture.join("missing"));
        private_dir(&fixture.join("existing"));
        private_dir(&fixture.join("existing/Too Loud Exports"));
        let result = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                "umask \"$1\" && exec \"$2\" --exact \"$3\"",
                "storage-umask",
                mask,
            ])
            .arg(std::env::current_exe().unwrap())
            .arg(&test_name)
            .env(FIXTURE, fixture)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            result.status.success() && stdout.contains("1 passed"),
            "mask {mask}\n{stdout}\n{stderr}"
        );
    }
}

#[cfg(target_os = "linux")]
fn check_inherited_umask(fixture: &Path) {
    let home = fixture.join("missing");
    let output = home.join("Too Loud Exports");
    let destination = Destination::Home(home.clone());
    if fixture.file_name() == Some(OsStr::new("0077")) {
        let binding = destination.review(None).unwrap();
        assert!(names(&home).is_empty());
        destination
            .publish(&binding, None, &name(), OP, BYTES)
            .unwrap();
        assert_eq!(output.metadata().unwrap().mode() & 0o7777, 0o700);
        assert_eq!(fs::read(output.join(name().as_str())).unwrap(), BYTES);
    } else {
        assert_eq!(destination.review(None), Err(Error::NeedsPrivateFolder));
        // Model a review made before the child inherited a restrictive mask.
        let previously_pinned = destination.inspect(None).unwrap();
        assert_eq!(
            destination.publish(&previously_pinned, None, &name(), OP, BYTES),
            Err(Error::NeedsPrivateFolder)
        );
        assert!(names(&home).is_empty());
    }

    let existing = fixture.join("existing");
    let output = existing.join("Too Loud Exports");
    let destination = Destination::Home(existing);
    let binding = destination.review(None).unwrap();
    destination
        .publish(&binding, None, &name(), OP, BYTES)
        .unwrap();
    let final_file = output.join(name().as_str());
    assert_eq!(final_file.metadata().unwrap().mode() & 0o7777, 0o600);
    assert_eq!(fs::read(final_file).unwrap(), BYTES);
    assert_eq!(names(&output), [name().as_str()]);
}

#[cfg(target_os = "macos")]
#[test]
fn native_folder_must_already_exist_on_macos() {
    let scratch = Scratch::new();
    let (home, destination) = scratch.home();
    assert_eq!(destination.review(None), Err(Error::NeedsPrivateFolder));
    let absent = destination.inspect(None).unwrap();
    assert_eq!(
        destination.publish(&absent, None, &name(), OP, BYTES),
        Err(Error::NeedsPrivateFolder)
    );
    assert!(names(&home).is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn mount_evidence_requires_a_single_valid_identity() {
    assert_eq!(
        parse_mount_id("pos:\t0\nmnt_id:\t42\nino:\t31\n"),
        Ok(NonZeroU64::new(42).unwrap())
    );
    for invalid in [
        "",
        "pos:\t0\n",
        "mnt_id:\t\n",
        "mnt_id:\t0\n",
        "mnt_id:\t-42\n",
        "mnt_id:\t+42\n",
        "mnt_id:\t4x\n",
        "mnt_id:\t18446744073709551616\n",
        "mnt_id:\t42\nmnt_id:\t42\n",
    ] {
        assert_eq!(parse_mount_id(invalid), Err(Error::Unavailable));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn separated_folders_use_the_mount_id_of_their_open_descriptors() {
    let scratch = Scratch::new();
    let (outputs, destination) = scratch.preview();
    let existing = scratch.0.join("project data");
    private_dir(&existing);
    let projects = existing.join("projects");
    let mount = mount_id(&File::open(&outputs).unwrap()).unwrap();
    assert_eq!(mount_id(&File::open(&existing).unwrap()).unwrap(), mount);
    assert_eq!(
        destination.review(None).unwrap().identities.project_mount,
        None
    );

    let mut prior = destination.review(Some(&projects)).unwrap();
    assert_eq!(prior.identities.project_mount, Some(mount));
    // Model both paths arriving on a different shared mount at admission.
    let other_mount = if mount.get() == 1 { 2 } else { mount.get() - 1 };
    prior.identities.project_mount = NonZeroU64::new(other_mount);
    assert_eq!(
        destination.publish(&prior, Some(&projects), &name(), OP, BYTES),
        Err(Error::Stale)
    );
    assert!(names(&outputs).is_empty());
    assert!(!projects.exists());
}
