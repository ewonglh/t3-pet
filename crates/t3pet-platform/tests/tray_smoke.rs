#![cfg(windows)]

// The tray thread is the one part of the platform glue that cannot be checked by a pure test: it
// owns a Win32 window and pumps its own messages, so this brings a real icon up, rebuilds it, and
// checks the thread joins on drop. Needs a desktop, like the monitor test.
use std::sync::mpsc;
use t3pet_core::DisplayMode;
use t3pet_platform::{TrayHandle, TrayState, tray_icon_from_sheet};

#[test]
fn the_tray_icon_comes_up_goes_away_and_joins_its_thread() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/pets/pip/spritesheet.png"
    ))
    .unwrap();
    let icon = tray_icon_from_sheet(&bytes).unwrap();
    let (tx, rx) = mpsc::channel();
    let handle = TrayHandle::spawn(
        icon,
        TrayState {
            head: "T3: Idle".to_owned(),
            source: "Live: reading T3 Code state".to_owned(),
            display: DisplayMode::Never,
            unread_count: 3,
            installed_pets: vec![("boba".to_owned(), "Boba".to_owned())],
            chosen_pet_key: Some("boba".to_owned()),
            ..TrayState::default()
        },
        tx,
    )
    .expect("the tray comes up");
    handle.update(TrayState {
        head: "T3: Working — a long title".repeat(10),
        gravity: true,
        following: true,
        unread_count: 0,
        ..TrayState::default()
    });
    std::thread::sleep(std::time::Duration::from_millis(400));
    drop(handle);
    assert!(rx.try_recv().is_err(), "nothing was clicked");
}
