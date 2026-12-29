fn main() {
  println!("cargo:rerun-if-changed=assets/app-icon/saga-window.ico");
  if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
    embed_resource::compile("saga-window.rc", embed_resource::NONE).manifest_required().unwrap();
  }
}
