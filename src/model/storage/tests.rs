use super::*;

fn torrent(number: usize, name: &str) -> Item {
    let mut item = Item::from_magnet(&format!("magnet:?xt=urn:btih:{number:040x}")).unwrap();
    item.name = name.to_string();
    item
}

#[test]
fn changing_destination_keeps_each_transfer_on_its_own_volume() {
    let home = tempfile::tempdir().unwrap();
    let (mut store, mut lib) = Store::open(home.path()).unwrap();
    let initial = store.root.clone();
    let next = home.path().join("Médiathèque externe");
    fs::create_dir(&next).unwrap();
    lib.items.push(torrent(1, "Example"));
    lib.items.push(torrent(2, "Example"));
    store.start(&mut lib, 0).unwrap();
    let old = store.open_path(Some(&lib.items[0])).unwrap();
    assert!(store.set_destination(&mut lib, old.clone()).is_err());
    fs::write(old.join("part"), b"original").unwrap();
    store.set_destination(&mut lib, next.clone()).unwrap();
    drop(store);

    let (mut store, mut lib) = Store::open(home.path()).unwrap();
    assert_eq!(store.open_path(None).unwrap(), next);
    assert_eq!(store.prepare_session(&lib).unwrap().len(), 2);
    assert!(matches!(
        store.start(&mut lib, 0).unwrap(),
        Command::Start {
            volume: Some(1),
            ..
        }
    ));
    assert!(matches!(
        store.start(&mut lib, 1).unwrap(),
        Command::Start {
            volume: Some(0),
            ..
        }
    ));
    let new = store.open_path(Some(&lib.items[1])).unwrap();
    assert_eq!(new, next.join("En cours/Example"));
    fs::write(new.join("part"), b"second").unwrap();
    lib.items[0].finished = true;
    store.finish(&mut lib, 0).unwrap();
    store.set_destination(&mut lib, initial.clone()).unwrap();
    drop(store);

    let (mut store, mut lib) = Store::open(home.path()).unwrap();
    assert_eq!(store.root, initial);
    assert_eq!(store.prepare_session(&lib).unwrap().len(), 2);
    assert!(matches!(
        store.start(&mut lib, 1).unwrap(),
        Command::Start {
            volume: Some(1),
            ..
        }
    ));
    lib.items[1].finished = true;
    store.finish(&mut lib, 1).unwrap();
    assert_eq!(store.prepare_session(&lib).unwrap().len(), 1);
    for (i, root, data) in [(0, initial, "original"), (1, next, "second")] {
        let dir = store.open_path(Some(&lib.items[i])).unwrap();
        assert_eq!(dir, root.join("Terminés/Example"));
        assert_eq!(fs::read_to_string(dir.join("part")).unwrap(), data);
    }
}

#[test]
fn invalid_or_offline_destination_never_redirects_a_download() {
    let home = tempfile::tempdir().unwrap();
    let (mut store, mut lib) = Store::open(home.path()).unwrap();
    let root = home.path().join("External");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("En cours"), b"obstacle").unwrap();
    assert!(store.set_destination(&mut lib, root.clone()).is_err());
    assert!(lib.destination.is_none());
    assert_eq!(store.root, store.default_root);
    fs::remove_file(root.join("En cours")).unwrap();
    store.set_destination(&mut lib, root.clone()).unwrap();
    lib.items.push(torrent(1, "Same"));
    store.start(&mut lib, 0).unwrap();
    fs::rename(&root, home.path().join("Offline")).unwrap();
    assert!(store.prepare_session(&lib).is_err());
    store
        .set_destination(&mut lib, store.default_root.clone())
        .unwrap();
    store.prepare_session(&lib).unwrap();
    lib.items.push(torrent(2, "Same"));
    store.start(&mut lib, 1).unwrap();
    assert!(store.start(&mut lib, 0).is_err());
    assert!(store.open_path(Some(&lib.items[0])).is_err());
    assert!(!root.exists());
}

#[test]
fn readable_folders_survive_restart_and_metadata_changes() {
    let home = tempfile::tempdir().unwrap();
    let (store, mut lib) = Store::open(home.path()).unwrap();
    assert_eq!(store.root, home.path().join("Documents/Rotten"));
    lib.items.push(torrent(1, "Magnet · 000000000000…"));
    lib.items.push(torrent(2, "Magnet · 111111111111…"));
    store.start(&mut lib, 0).unwrap();
    store.start(&mut lib, 1).unwrap();
    let working = store.open_path(Some(&lib.items[0])).unwrap();
    assert_eq!(working, store.downloads.join("Téléchargement"));
    assert_eq!(
        store.open_path(Some(&lib.items[1])).unwrap(),
        store.downloads.join("Téléchargement (2)")
    );
    fs::write(working.join("data.iso"), b"local pieces").unwrap();
    lib.items[0].name = "Linux Mint 22.3.iso".into();
    store.save(&lib).unwrap();
    drop(store);
    let (store, mut lib) = Store::open(home.path()).unwrap();
    store.organize(&mut lib).unwrap();
    assert!(
        matches!(store.start(&mut lib, 0).unwrap(), Command::Start {directory, ..} if directory == "Téléchargement")
    );
    let other = store.root.join("Terminés/Linux Mint 22.3");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("data.iso"), b"other").unwrap();
    lib.items[0].finished = true;
    store.finish(&mut lib, 0).unwrap();
    assert!(!working.exists());
    let saved = store.open_path(Some(&lib.items[0])).unwrap();
    assert_eq!(saved, store.root.join("Terminés/Linux Mint 22.3 (2)"));
    assert_eq!(fs::read(saved.join("data.iso")).unwrap(), b"local pieces");
    assert_eq!(fs::read(other.join("data.iso")).unwrap(), b"other");
    assert!(!store.legacy.exists());
}

#[test]
fn upgrades_old_library_once_and_preserves_orphans_without_requeuing() {
    let home = tempfile::tempdir().unwrap();
    let (store, _) = Store::open(home.path()).unwrap();
    let a = torrent(1, "Démo.zip");
    let mut b = torrent(2, "Démo.zip");
    b.finished = true;
    for (id, name) in [(&a.id, "1"), (&b.id, "2"), (&"f".repeat(40), "3")] {
        let path = store.legacy.join(id);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("Démo.zip"), name.as_bytes()).unwrap();
    }
    fs::create_dir(store.legacy.join("Personnel")).unwrap();
    let old = serde_json::json!({"items": [a,b],"profile":null});
    fs::write(store.folder.join("library.json"), old.to_string()).unwrap();
    drop(store);
    let (store, mut lib) = Store::open(home.path()).unwrap();
    store.organize(&mut lib).unwrap();
    assert_eq!(lib.items.len(), 2);
    for (folder, data) in [("En cours", "1"), ("Terminés", "2"), ("Archives", "3")] {
        assert_eq!(
            fs::read(store.root.join(folder).join("Démo/Démo.zip")).unwrap(),
            data.as_bytes()
        );
    }
    assert!(store.legacy.join("Personnel").exists());
    let unrelated = store.legacy.join("e".repeat(40));
    fs::create_dir(&unrelated).unwrap();
    drop(store);
    let (store, mut lib) = Store::open(home.path()).unwrap();
    store.organize(&mut lib).unwrap();
    assert!(unrelated.exists());
    assert!(
        matches!(store.start(&mut lib, 0).unwrap(), Command::Start { directory, .. } if directory == "Démo")
    );
}

#[test]
fn resumes_interrupted_rename_without_duplicating_files() {
    let home = tempfile::tempdir().unwrap();
    let (store, mut lib) = Store::open(home.path()).unwrap();
    lib.items.push(torrent(1, "Archive.zip"));
    store.start(&mut lib, 0).unwrap();
    let src = store.downloads.join("Archive");
    let dst = store.root.join("Terminés/Archive");
    fs::write(src.join("file"), b"saved").unwrap();
    lib.items[0].finished = true;
    lib.items[0].moving_to = Some(Location::Finished("Archive".into()));
    store.save(&lib).unwrap();
    move_dir(&src, &dst).unwrap();
    drop(store);
    let (store, mut lib) = Store::open(home.path()).unwrap();
    store.organize(&mut lib).unwrap();
    assert!(lib.items[0].moving_to.is_none());
    assert_eq!(store.open_path(Some(&lib.items[0])).unwrap(), dst);
    assert_eq!(fs::read(dst.join("file")).unwrap(), b"saved");
    assert_eq!(fs::read_dir(store.root.join(FINISHED)).unwrap().count(), 1);
}

#[test]
fn path_safety_and_exclusive_moves() {
    for name in [
        "..",
        ".hidden",
        "../outside",
        "C:\\bad",
        "/tmp",
        "a\0b",
        "COM1",
        "nul.dat",
        "AUX",
        "CON",
        "a.",
    ] {
        assert!(!valid_name(name), "{name:?}");
        assert!(valid_name(&title(name)));
    }
    assert!(valid_name(&title(&"猫".repeat(500))));
    assert_eq!(title("..//Une : démo ?*.mkv"), "Une démo");
    let home = tempfile::tempdir().unwrap();
    let a = home.path().join("one");
    let b = home.path().join("two");
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    assert!(move_dir(&a, &b).is_err());
    assert!(a.is_dir() && b.is_dir());
}

#[cfg(unix)]
#[test]
fn refuses_a_symlink_in_place_of_the_working_directory() {
    let home = tempfile::tempdir().unwrap();
    let (store, mut lib) = Store::open(home.path()).unwrap();
    lib.items.push(torrent(1, "Example"));
    store.start(&mut lib, 0).unwrap();
    let folder = store.downloads.join("Example");
    fs::rename(&folder, store.downloads.join("Original")).unwrap();
    std::os::unix::fs::symlink(home.path(), folder).unwrap();
    assert!(store.start(&mut lib, 0).is_err());
    assert!(store.open_path(Some(&lib.items[0])).is_err());
}

#[test]
fn videos_are_scoped_to_finished_torrent_directories() {
    let home = tempfile::tempdir().unwrap();
    let (store, mut library) = Store::open(home.path()).unwrap();
    library.items.push(torrent(1, "Series"));
    assert!(store.video_dir(&library.items[0]).is_none());
    store.start(&mut library, 0).unwrap();
    assert!(store.video_dir(&library.items[0]).is_none());
    let dir = store.open_path(Some(&library.items[0])).unwrap();
    fs::create_dir(dir.join("Season")).unwrap();
    for file in ["A.MKV", "Season/B.mp4", "cover.jpg", "read.me"] {
        fs::write(dir.join(file), "data").unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(home.path(), dir.join("linked")).unwrap();
    library.items[0].finished = true;
    store.finish(&mut library, 0).unwrap();
    let item = &mut library.items[0];
    let dir = store.video_dir(item).unwrap();
    let videos = Store::videos(dir.clone());
    assert_eq!(
        videos,
        [PathBuf::from("A.MKV"), PathBuf::from("Season/B.mp4")]
    );
    item.videos = Some(videos);
    assert_eq!(store.video_path(item, 1).unwrap(), dir.join("Season/B.mp4"));
    fs::remove_file(dir.join("A.MKV")).unwrap();
    assert!(store.video_path(item, 0).is_err());
    assert!(!serde_json::to_string(item).unwrap().contains("B.mp4"));
}

#[test]
fn removal_is_confined_to_the_recorded_files_and_pinned_volume() {
    let home = tempfile::tempdir().unwrap();
    let (mut store, mut lib) = Store::open(home.path()).unwrap();
    lib.items.push(torrent(1, "Series"));
    assert!(store.local_removal(&lib, 0).is_err());
    store.allocate(&mut lib, 0).unwrap();
    let dir = store.open_path(Some(&lib.items[0])).unwrap();
    fs::create_dir(dir.join("Season")).unwrap();
    let linked = dir.join("Season/Episode.mkv");
    let other = dir.join("Season/Notes.txt");
    fs::write(&linked, "video").unwrap();
    fs::write(&other, "notes").unwrap();
    let root = home.path().join("Other drive");
    fs::create_dir(&root).unwrap();
    store.set_destination(&mut lib, root).unwrap();
    lib.items[0].files = vec!["Season/Episode.mkv".into(), "../Other/secret".into()];
    assert!(store.local_removal(&lib, 0).unwrap().run().is_err());
    assert!(linked.exists());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(home.path(), dir.join("link")).unwrap();
        lib.items[0].files[1] = "link/secret".into();
        assert!(store.local_removal(&lib, 0).unwrap().run().is_err());
        assert!(linked.exists());
    }
    lib.items[0].files.pop();
    for _ in 0..2 {
        store.local_removal(&lib, 0).unwrap().run().unwrap();
        assert!(!linked.exists() && other.exists());
    }
}

#[test]
fn old_torrent_metadata_supplies_the_file_names() {
    let source = b"d4:infod6:lengthi5e4:name8:test.bin12:piece lengthi16384e6:pieces20:12345678901234567890ee";
    let item = Item::from_torrent(source, None).unwrap();
    assert_eq!(item.transfer_files().unwrap(), ["test.bin"]);
}
