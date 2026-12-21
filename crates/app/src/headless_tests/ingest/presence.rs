use super::*;

#[test]
fn failed_files_are_not_counted_as_copied() {
    let shoot = Shoot::new();
    let card = shoot.card("NIKON D5", &[("a1.NEF", 1), ("a2.NEF", 2), ("a3.NEF", 3)]);
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ingest_refusing(&shoot, &[&card], &["a1.NEF", "a3.NEF"], &gate);
    wait_until_idle(&mut app);
    app.settle();

    assert!(app.shows_text("1 card · 1 copied · 2 failed"));
}
