pub mod execute;
pub mod undo;

#[cfg(test)]
mod tests {
    use super::execute::*;
    use super::undo::*;
    use crate::classifier::{default_config, Classifier};
    use crate::filesystem::scanner::{scan, ScanOptions};
    use crate::journal::{self, Entry, Journal};
    use crate::planner::{build, ConflictPolicy, Plan, PlanOptions};
    use std::collections::HashSet;
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;

    fn plan_for(root: &Path, opts: PlanOptions) -> Plan {
        let cancel = AtomicBool::new(false);
        let out = scan(root, &ScanOptions::default(), &cancel, 100, |_| {});
        let c = Classifier::new(&default_config()).unwrap();
        build("p".into(), root, &out.files, &c, &opts).unwrap()
    }

    fn all(plan: &Plan) -> HashSet<u32> {
        plan.items.iter().map(|i| i.id).collect()
    }

    fn mixed(root: &Path) {
        for (n, body) in [
            ("report.pdf", "pdf"),
            ("photo.JPG", "jpg"),
            ("clip.mp4", "mp4"),
            ("song.mp3", "mp3"),
            ("table.xlsx", "xlsx"),
            ("thing.unknownext", "?"),
        ] {
            fs::write(root.join(n), body).unwrap();
        }
    }

    #[test]
    fn organizes_and_undoes_end_to_end() {
        let d = tempfile::tempdir().unwrap();
        let j = tempfile::tempdir().unwrap();
        let r = d.path();
        mixed(r);
        fs::create_dir(r.join("Documents")).unwrap();
        fs::write(r.join("Documents/report.pdf"), "existing").unwrap();

        let plan = plan_for(r, PlanOptions::default());
        let cancel = AtomicBool::new(false);
        let mut seen = 0;
        let rep = execute(&plan, &all(&plan), false, j.path(), "op1", &cancel, |_, _, _| seen += 1).unwrap();
        assert_eq!(rep.failed, 0, "{:?}", rep.items);
        assert_eq!(rep.moved, 6);
        assert_eq!(seen, 7);
        assert_eq!(fs::read_to_string(r.join("Documents/report.pdf")).unwrap(), "existing");
        assert_eq!(fs::read_to_string(r.join("Documents/report (1).pdf")).unwrap(), "pdf");
        assert!(r.join("Images/photo.JPG").exists());
        assert!(r.join("Videos/clip.mp4").exists());
        assert!(r.join("Audio/song.mp3").exists());
        assert!(r.join("Spreadsheets/table.xlsx").exists());
        assert!(r.join("Other/thing.unknownext").exists());
        assert!(!r.join("report.pdf").exists());

        let u = undo(j.path(), "op1", false).unwrap();
        assert_eq!(u.failed, 0, "{:?}", u.items);
        assert_eq!(u.restored, 6);
        assert_eq!(fs::read_to_string(r.join("report.pdf")).unwrap(), "pdf");
        assert!(r.join("photo.JPG").exists());
        // Folders we created and emptied are gone; the pre-existing one stays.
        assert!(!r.join("Images").exists());
        assert!(r.join("Documents/report.pdf").exists());
        let h = journal::list(j.path());
        assert!(h[0].undone);
    }

    #[test]
    fn skip_policy_and_selection() {
        let d = tempfile::tempdir().unwrap();
        let j = tempfile::tempdir().unwrap();
        let r = d.path();
        mixed(r);
        fs::create_dir(r.join("Documents")).unwrap();
        fs::write(r.join("Documents/report.pdf"), "existing").unwrap();
        let plan = plan_for(r, PlanOptions { conflict_policy: ConflictPolicy::Skip, ..Default::default() });
        let only: HashSet<u32> = plan
            .items
            .iter()
            .filter(|i| i.file_name == "report.pdf" && i.relative_source == "report.pdf" || i.file_name == "clip.mp4")
            .map(|i| i.id)
            .collect();
        let cancel = AtomicBool::new(false);
        let rep = execute(&plan, &only, false, j.path(), "op2", &cancel, |_, _, _| {}).unwrap();
        assert_eq!((rep.moved, rep.skipped), (1, 1));
        assert!(r.join("report.pdf").exists());
        assert!(r.join("photo.JPG").exists(), "unselected files are untouched");
    }

    #[test]
    fn replace_requires_confirmation_and_is_undoable() {
        let d = tempfile::tempdir().unwrap();
        let j = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::write(r.join("a.txt"), "new").unwrap();
        fs::create_dir(r.join("Documents")).unwrap();
        fs::write(r.join("Documents/a.txt"), "old").unwrap();
        let plan = plan_for(r, PlanOptions { conflict_policy: ConflictPolicy::Replace, ..Default::default() });
        let cancel = AtomicBool::new(false);
        assert!(execute(&plan, &all(&plan), false, j.path(), "op3", &cancel, |_, _, _| {}).is_err());
        let rep = execute(&plan, &all(&plan), true, j.path(), "op4", &cancel, |_, _, _| {}).unwrap();
        assert_eq!(rep.moved, 1, "{:?}", rep.items);
        assert_eq!(fs::read_to_string(r.join("Documents/a.txt")).unwrap(), "new");
        let backup = r.join(REPLACED_DIR).join("op4");
        assert!(fs::read_dir(&backup).unwrap().count() == 1, "old file kept aside");
        undo(j.path(), "op4", false).unwrap();
        assert_eq!(fs::read_to_string(r.join("a.txt")).unwrap(), "new");
        assert_eq!(fs::read_to_string(r.join("Documents/a.txt")).unwrap(), "old");
    }

    #[test]
    fn undo_never_overwrites_and_offers_suffix() {
        let d = tempfile::tempdir().unwrap();
        let j = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::write(r.join("a.txt"), "mine").unwrap();
        let plan = plan_for(r, PlanOptions::default());
        let cancel = AtomicBool::new(false);
        execute(&plan, &all(&plan), false, j.path(), "op5", &cancel, |_, _, _| {}).unwrap();
        fs::write(r.join("a.txt"), "someone else's").unwrap();

        let u = undo(j.path(), "op5", false).unwrap();
        assert_eq!((u.restored, u.blocked_by_existing), (0, 1));
        assert_eq!(fs::read_to_string(r.join("a.txt")).unwrap(), "someone else's");
        assert!(r.join("Documents/a.txt").exists());

        let u = undo(j.path(), "op5", true).unwrap();
        assert_eq!(u.restored, 1);
        assert_eq!(fs::read_to_string(r.join("a (1).txt")).unwrap(), "mine");
        assert_eq!(fs::read_to_string(r.join("a.txt")).unwrap(), "someone else's");
    }

    #[test]
    fn undo_refuses_changed_files() {
        let d = tempfile::tempdir().unwrap();
        let j = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::write(r.join("a.txt"), "mine").unwrap();
        let plan = plan_for(r, PlanOptions::default());
        let cancel = AtomicBool::new(false);
        execute(&plan, &all(&plan), false, j.path(), "op6", &cancel, |_, _, _| {}).unwrap();
        fs::write(r.join("Documents/a.txt"), "edited and longer").unwrap();
        let u = undo(j.path(), "op6", false).unwrap();
        assert_eq!(u.failed, 1);
        assert!(r.join("Documents/a.txt").exists());
    }

    #[test]
    fn cancel_leaves_rest_untouched() {
        let d = tempfile::tempdir().unwrap();
        let j = tempfile::tempdir().unwrap();
        let r = d.path();
        mixed(r);
        let plan = plan_for(r, PlanOptions::default());
        let cancel = AtomicBool::new(true);
        let rep = execute(&plan, &all(&plan), false, j.path(), "op7", &cancel, |_, _, _| {}).unwrap();
        assert!(rep.cancelled);
        assert_eq!(rep.moved, 0);
        assert_eq!(rep.not_run, 6);
        assert!(r.join("report.pdf").exists());
    }

    #[test]
    fn recovers_interrupted_moves() {
        let d = tempfile::tempdir().unwrap();
        let j = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::create_dir(r.join("Documents")).unwrap();
        // 0: crashed after hard-linking but before unlinking the source.
        fs::write(r.join("a.txt"), "a").unwrap();
        fs::hard_link(r.join("a.txt"), r.join("Documents/a.txt")).unwrap();
        // 1: crashed after the move finished but before "done" was logged.
        fs::write(r.join("Documents/b.txt"), "b").unwrap();
        // 2: crashed mid-copy, leaving one of our temp files.
        fs::write(r.join("c.txt"), "c").unwrap();
        fs::write(r.join("Documents/.c.txt.123.filesorter-tmp"), "partial").unwrap();

        let mut jn = Journal::create(j.path(), "op8").unwrap();
        jn.append(&Entry::Header { op_id: "op8".into(), created_at: 1, source_root: r.into(), destination_root: r.into(), total: 3 }).unwrap();
        for (seq, n) in [(0, "a.txt"), (1, "b.txt"), (2, "c.txt")] {
            jn.append(&Entry::Begin { seq, src: r.join(n), dest: r.join("Documents").join(n), backup: None }).unwrap();
        }
        drop(jn);

        let notes = recover(j.path());
        let get = |n: &str| notes.iter().find(|x| x.file_name == n).unwrap().outcome.clone();
        assert_eq!(get("a.txt"), "rolled back");
        assert_eq!(get("b.txt"), "completed");
        assert_eq!(get("c.txt"), "not moved");
        assert!(r.join("a.txt").exists() && !r.join("Documents/a.txt").exists());
        assert!(r.join("c.txt").exists());
        assert!(!r.join("Documents/.c.txt.123.filesorter-tmp").exists());
        // Recovered operation is closed and can be undone for the completed file.
        assert!(recover(j.path()).is_empty());
        let u = undo(j.path(), "op8", false).unwrap();
        assert_eq!(u.restored, 1);
        assert!(r.join("b.txt").exists());
    }
}
