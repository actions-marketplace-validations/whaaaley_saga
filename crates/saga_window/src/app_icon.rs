use crate::title_bar::SMALLEST;
use gpui::{Bounds, Pixels, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use image::RgbaImage;
use std::sync::Arc;

const SQUARE: &[u8] = include_bytes!("../assets/app-icon/256.png");

/// The name of the launcher entry, by which a desktop finds the window's icon.
const NAME: &str = "saga-window";

/// The picture X11 is given with the window itself.
fn square() -> Arc<RgbaImage> {
  Arc::new(image::load_from_memory(SQUARE).map(|square| square.to_rgba8()).unwrap_or_default())
}

/// What the desktop is told about the window when it opens.
pub fn window_options(bounds: Bounds<Pixels>) -> WindowOptions {
  WindowOptions {
    window_bounds: Some(WindowBounds::Windowed(bounds)),
    inactive_frame_interval: None,
    app_id: Some(String::from(NAME)),
    icon: cfg!(target_os = "linux").then(square),
    titlebar: Some(TitlebarOptions {
      appears_transparent: cfg!(windows),
      ..TitlebarOptions::default()
    }),
    window_min_size: (!cfg!(target_os = "macos")).then(|| size(px(SMALLEST.0), px(SMALLEST.1))),
    ..WindowOptions::default()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::style::{LINE, PANEL};
  use resvg::{tiny_skia, usvg};
  use std::path::{Path, PathBuf};
  use std::{env, fs};

  const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
  const BARE: [u8; 4] = [20, 147, 78, 255];
  const GREEN: [u8; 4] = [34, 197, 94, 255];

  fn asset(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(name)
  }

  fn text(name: &str) -> String {
    fs::read_to_string(asset(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
  }

  fn file(size: u32) -> PathBuf {
    asset(&format!("app-icon/{size}.png"))
  }

  fn picture(size: u32) -> RgbaImage {
    image::open(file(size)).unwrap_or_else(|error| panic!("{size}: {error}")).to_rgba8()
  }

  fn logo() -> String {
    let logo = text("../../../assets/saga-logo.svg");
    let path = logo.split_once(" d=\"").and_then(|(_, rest)| rest.split_once('"')).expect("the logo is one path").0;
    path.to_owned()
  }

  fn stroked([red, green, blue, _]: [u8; 4], width: u32) -> String {
    format!(r##"d="{}" fill="none" stroke="rgb({red},{green},{blue})" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round""##, logo())
  }

  fn drawing(size: u32) -> String {
    let svg = |view: &str, parts: String| format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}" width="{size}" height="{size}">{parts}</svg>"#);
    if size < 32 {
      let view = if size == 16 { "-4 -16.75 408 408" } else { "0 0 400 400" };
      return svg(view, format!("<path {}/>", stroked(BARE, 30)));
    }
    let square = format!(r##"<rect width="512" height="512" rx="112" fill="#{PANEL:06x}"/>"##);
    let rim = format!(r##"<rect x="4" y="4" width="504" height="504" rx="108" fill="none" stroke="#{LINE:06x}" stroke-width="8"/>"##);
    svg("0 0 512 512", format!(r#"{square}{rim}<path transform="translate(56 56)" {}/>"#, stroked(GREEN, 26)))
  }

  fn drawn(size: u32) -> tiny_skia::Pixmap {
    let tree = usvg::Tree::from_str(&drawing(size), &usvg::Options::default()).unwrap();
    let mut pixmap = tiny_skia::Pixmap::new(size, size).unwrap();
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
    pixmap
  }

  /// The Windows icon file: a table of the pictures, then the PNG files as they are.
  fn packed(pictures: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let count = u16::try_from(pictures.len()).unwrap();
    let mut table = [0u16, 1, count].map(u16::to_le_bytes).concat();
    let mut offset = 6 + 16 * u32::from(count);
    for (size, bytes) in pictures {
      let side = u8::try_from(*size).unwrap_or(0);
      let length = u32::try_from(bytes.len()).unwrap();
      table.extend([side, side, 0, 0, 1, 0, 32, 0]);
      table.extend([length, offset].map(u32::to_le_bytes).concat());
      offset += length;
    }
    pictures.iter().fold(table, |file, (_, bytes)| [file, bytes.clone()].concat())
  }

  fn rgba(color: u32) -> [u8; 4] {
    let [_, red, green, blue] = color.to_be_bytes();
    [red, green, blue, 255]
  }

  #[test]
  fn each_picture_is_the_logo_in_the_window_s_own_colors() {
    let anew = env::var_os("SAGA_DRAW_ICONS").is_some();
    for size in SIZES {
      let expected = drawn(size).encode_png().unwrap();
      anew.then(|| fs::write(file(size), &expected).unwrap());
      let (shown, expected) = (picture(size), image::load_from_memory(&expected).unwrap().to_rgba8());
      assert_eq!(shown.dimensions(), (size, size));
      let off = shown.iter().zip(expected.iter()).map(|(one, other)| one.abs_diff(*other)).max();
      assert!(off <= Some(2), "{size}: a color is off by {off:?}");
    }
    let pictures = SIZES.map(|size| (size, fs::read(file(size)).unwrap()));
    anew.then(|| fs::write(asset("app-icon/saga-window.ico"), packed(&pictures)).unwrap());
    assert!(fs::read(asset("app-icon/saga-window.ico")).unwrap() == packed(&pictures));
  }

  #[test]
  fn below_32_pixels_the_logo_is_bare_and_from_32_up_it_stands_on_the_rimmed_square() {
    let bare = picture(16);
    assert_eq!((bare.get_pixel(8, 8).0, bare.get_pixel(8, 5).0[3] < 255), (BARE, true));
    for size in [16, 20, 24] {
      let picture = picture(size);
      assert_eq!([0, size / 9, size - 1].map(|at| picture.get_pixel(at, at).0[3]), [0; 3], "{size}");
    }
    for size in [64, 128, 256] {
      let (picture, middle, between) = (picture(size), size / 2, size * 232 / 512);
      let found = [(0, 0), (middle, 0), (middle, between), (middle, middle)].map(|(x, y)| picture.get_pixel(x, y).0);
      assert_eq!(found, [[0; 4], rgba(LINE), rgba(PANEL), GREEN], "{size}");
    }
    assert_eq!(picture(32).get_pixel(32 / 9, 32 / 9).0, rgba(PANEL));
  }

  #[test]
  fn the_launcher_entry_opens_every_saga_and_goes_with_the_window() {
    let entry = text("launcher/saga-window.desktop");
    let of = |key: &str| entry.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix('='));
    assert_eq!(entry.lines().next(), Some("[Desktop Entry]"));
    assert_eq!([of("Type"), of("Name"), of("Terminal")], [Some("Application"), Some("Saga"), Some("false")]);

    let options = window_options(Bounds::default());
    assert_eq!([of("Icon"), of("StartupWMClass")], [options.app_id.as_deref(); 2]);
    assert_eq!(options.app_id.as_deref(), Some("saga-window"));
    let carried = options.icon.map(|icon| (*icon).clone());
    assert!(carried == cfg!(target_os = "linux").then(|| picture(256)));
  }

  /// Packs two small programs as a release does, and installs them by README's own lines into a home of its own.
  #[cfg(target_os = "linux")]
  fn installed(name: &str, data: Option<&str>, prepare: impl Fn(&Path)) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let home = env::temp_dir().join(format!("saga {name} {}", std::process::id()));
    let built = home.join("built");
    fs::create_dir_all(&built).unwrap();
    for program in ["saga", "saga-window"] {
      fs::write(built.join(program), format!("#!/bin/sh\necho {program} $*")).unwrap();
      fs::set_permissions(built.join(program), PermissionsExt::from_mode(0o755)).unwrap();
    }
    prepare(&home);
    let runs = |command: &mut std::process::Command| {
      let command = command.env("HOME", &home).env_remove("XDG_DATA_HOME").current_dir(&root);
      let run = command.envs(data.map(|data| ("XDG_DATA_HOME", home.join(data)))).output().unwrap();
      assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    };
    runs(std::process::Command::new("scripts/ci/pack.sh").arg(home.join("saga-linux-x86_64")).arg(&built));

    let readme = fs::read_to_string(root.join("README.md")).unwrap();
    let block = readme.split("```").find(|block| block.contains("saga-linux-x86_64.tar.gz")).unwrap();
    let script = block
      .replace("curl -fsSL https://github.com/whaaaley/saga/releases/latest/download/", "cat ~/")
      .replace("saga --version", "~/.local/bin/saga --version");
    runs(std::process::Command::new("sh").arg("-euc").arg(script.strip_prefix("sh").unwrap()));
    home
  }

  #[cfg(target_os = "linux")]
  fn holds_the_entry_and_the_icons(data: &Path) {
    let read = |name: &str| fs::read(data.join(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
    assert!(read("applications/saga-window.desktop") == fs::read(asset("launcher/saga-window.desktop")).unwrap());
    for size in [16, 24, 32, 48, 64, 96, 128, 256] {
      assert!(read(&format!("icons/hicolor/{size}x{size}/apps/saga-window.png")) == fs::read(file(size)).unwrap(), "{size}");
    }
    assert_eq!(fs::read_dir(data.join("icons/hicolor")).unwrap().count(), 8);
  }

  #[cfg(target_os = "linux")]
  #[test]
  fn readme_s_install_lines_put_the_entry_and_the_icons_beside_the_programs() {
    let home = installed("install", None, |_| ());
    for program in ["saga", "saga-window"] {
      let run = std::process::Command::new(home.join(".local/bin").join(program)).output().unwrap_or_else(|error| panic!("{program}: {error}"));
      assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), program);
    }
    holds_the_entry_and_the_icons(&home.join(".local/share"));
    fs::remove_dir_all(&home).unwrap();
  }

  #[cfg(target_os = "linux")]
  #[test]
  fn the_install_lines_follow_a_data_folder_of_the_user_s_own() {
    let home = installed("data", Some(".data"), |_| ());
    holds_the_entry_and_the_icons(&home.join(".data"));
    fs::remove_dir_all(&home).unwrap();
  }

  #[cfg(target_os = "linux")]
  #[test]
  fn an_older_icon_cache_does_not_hide_the_icons() {
    let icons = |home: &Path| home.join(".local/share/icons/hicolor");
    let changed = |path: PathBuf| fs::metadata(path).unwrap().modified().unwrap();
    let home = installed("cache", None, |home| {
      for size in [16, 24, 32, 48, 64, 96, 128, 256] {
        fs::create_dir_all(icons(home).join(format!("{size}x{size}/apps"))).unwrap();
      }
      let cache = fs::File::create(icons(home).join("icon-theme.cache")).unwrap();
      let before = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
      cache.set_modified(before).unwrap();
      fs::File::open(icons(home)).unwrap().set_modified(before).unwrap();
    });
    // GTK reads the cache instead of the folder unless the folder is the newer one.
    assert!(changed(icons(&home)) > changed(icons(&home).join("icon-theme.cache")));
    fs::remove_dir_all(&home).unwrap();
  }

  #[cfg(target_os = "linux")]
  #[test]
  fn installing_leaves_who_may_open_the_user_s_folders_as_it_was() {
    use std::os::unix::fs::PermissionsExt;
    let folder = |home: &Path| home.join(".local/share/applications");
    let home = installed("mode", None, |home| {
      fs::create_dir_all(folder(home)).unwrap();
      fs::set_permissions(folder(home), PermissionsExt::from_mode(0o700)).unwrap();
    });
    assert_eq!(fs::metadata(folder(&home)).unwrap().permissions().mode() & 0o777, 0o700);
    fs::remove_dir_all(&home).unwrap();
  }

  #[cfg(target_os = "linux")]
  #[test]
  fn the_launcher_starts_the_window_in_a_session_that_does_not_look_in_the_user_s_programs() {
    let home = installed("session", None, |_| ());
    let entry = text("launcher/saga-window.desktop");
    let line = entry.lines().find_map(|line| line.strip_prefix("Exec=")).unwrap();
    let run = std::process::Command::new("/bin/sh").arg("-c").arg(line).env("HOME", &home).env("PATH", "/usr/bin:/bin").output().unwrap();
    fs::remove_dir_all(&home).unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "saga-window --all", "{}", String::from_utf8_lossy(&run.stderr));
  }
}
