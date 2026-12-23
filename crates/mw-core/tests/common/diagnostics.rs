//! Вымышленные файлы, одинаковые для программы Windows, приёмника и браузера.
pub const FIXTURES: [&[u8]; 9] = [
    include_bytes!("../../../../apps/pc-diagnostics/tests/fixtures/v1/01-before.mwdiag"),
    include_bytes!("../../../../apps/pc-diagnostics/tests/fixtures/v1/02-after.mwdiag"),
    include_bytes!("../../../../apps/pc-diagnostics/tests/fixtures/v1/03-keyboard.mwdiag"),
    include_bytes!("../../../../apps/pc-diagnostics/tests/fixtures/v1/04-partial.mwdiag"),
    include_bytes!("../../../../apps/pc-diagnostics/tests/fixtures/v1/05-inspection.mwdiag"),
    include_bytes!("../../../../apps/pc-diagnostics/tests/fixtures/v1/06-protected.mwdiag"),
    include_bytes!("../../../../apps/pc-diagnostics/tests/fixtures/v1/07-no-sensors.mwdiag"),
    include_bytes!("../../../../apps/pc-diagnostics/tests/fixtures/v1/08-unknown.mwdiag"),
    include_bytes!("../../../../apps/pc-diagnostics/tests/fixtures/v1/09-truncated.mwdiag"),
];

pub fn file(n: usize) -> Vec<u8> {
    FIXTURES[n - 1].to_owned()
}

pub fn edited(n: usize, edit: impl FnOnce(&mut pcd::Report)) -> Vec<u8> {
    let mut report = pcd::report::decode(std::io::Cursor::new(FIXTURES[n - 1])).unwrap();
    edit(&mut report);
    pcd::report::encode(&report).unwrap()
}
