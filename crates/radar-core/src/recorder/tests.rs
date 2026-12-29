use super::*;

fn folder(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("potato-recorder-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}



#[test]
fn openings_are_only_added_to_and_each_battle_once() {
    let dir = folder("file");
    let file = dir.join(FILE);
    let open = |id: &str, p: f64| Opening::new(id, p);
    assert!(openings(&file).is_empty());
    assert_eq!(add(&file, vec![open("20261220_010000", 0.4)]).unwrap(), 1);
    assert_eq!(add(&file, vec![open("20261220_010000", 0.9), open("20261221_010000", 0.6)]).unwrap(), 1);
    let two: HashMap<String, f64> = [("20261220_010000".to_owned(), 0.4), ("20261221_010000".to_owned(), 0.6)].into();
    assert_eq!(openings(&file), two);
    // a line cut off by a crash costs itself, not the one after it
    let whole = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{whole}{{\"id\":\"20261222_0")).unwrap();
    assert_eq!(add(&file, vec![open("20261223_010000", 0.7)]).unwrap(), 1);
    assert!(std::fs::read_to_string(&file).unwrap().starts_with(&whole));
    assert_eq!(openings(&file).len(), 3);
    // another model's openings are neither used nor brought in, and do not stand in the way of today's
    let other = Opening { model: "0000000000000000".into(), ..open("20261224_010000", 0.2) };
    assert_eq!(add(&file, vec![other.clone()]).unwrap(), 0);
    std::fs::write(&file, format!("{}\n", serde_json::to_string(&other).unwrap())).unwrap();
    assert!(openings(&file).is_empty());
    assert_eq!(add(&file, vec![open("20261224_010000", 0.3)]).unwrap(), 1);
    assert_eq!(openings(&file)["20261224_010000"], 0.3);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_read_is_left_as_it_is() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = folder("locked");
    let file = dir.join(FILE);
    let mine = vec![Opening::new("20261220_010000", 0.4)];
    assert_eq!(add(&file, mine).unwrap(), 1);
    let before = std::fs::read(&file).unwrap();
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
    let new = || vec![Opening::new("20261221_010000", 0.6)];
    assert!(add(&file, new()).is_err());
    drop(held);
    assert_eq!(std::fs::read(&file).unwrap(), before);
    // and it can be tried again
    assert_eq!((add(&file, new()).unwrap(), openings(&file).len()), (1, 2));
    // no plain file: nothing is written through it
    std::fs::create_dir(dir.join("folder")).unwrap();
    assert!(add(&dir.join("folder"), new()).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
