#[path = "../scripts/build/windows_identity.rs"]
mod windows_identity;

fn main() {
    windows_identity::embed("Native Client", None);
}
