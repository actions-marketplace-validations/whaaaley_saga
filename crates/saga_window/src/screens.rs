use crate::components::file_name;
use crate::list_rows::ListRow;
use crate::parse::View;
use crate::picture;
use crate::picture::Picture;
use crate::style::{LINE, MONO_FAMILY, MUTED, PANEL};
use gpui::{AnyElement, App, Image, ImageFormat, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, SvgRenderer, Window, div, px, rgb};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub(crate) type Open = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Screen {
  pub(crate) path: PathBuf,
  pub(crate) image: Option<Arc<Picture>>,
}

pub(crate) fn shown_name(path: &Path) -> String {
  path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

pub(crate) fn undecodable(path: &Path) -> String {
  format!("cannot show {}", shown_name(path))
}

fn full_image(path: &Path) -> Option<Arc<gpui::RenderImage>> {
  let bytes = std::fs::read(path).ok()?;
  Image::from_bytes(ImageFormat::Png, bytes).to_image_data(SvgRenderer::new(Arc::new(()))).ok()
}

pub(crate) fn decode(path: &Path) -> Option<Arc<Picture>> {
  Some(Arc::new(Picture::new(full_image(path)?)))
}

const THUMB_PIXELS: u32 = 2 * THUMB_WIDTH as u32;

type Stamp = (Option<std::time::SystemTime>, u64);

type Thumbnails = HashMap<PathBuf, (Stamp, Option<Arc<Picture>>)>;

static THUMBNAILS: Mutex<Option<Thumbnails>> = Mutex::new(None);

fn stamp(path: &Path) -> Stamp {
  std::fs::metadata(path).map_or((None, 0), |meta| (meta.modified().ok(), meta.len()))
}

fn thumbnail_of(path: &Path) -> Option<Arc<Picture>> {
  let now = stamp(path);
  let mut cache = THUMBNAILS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
  let held = cache.get_or_insert_with(HashMap::new);
  if let Some((_, image)) = held.get(path).filter(|(at, _)| *at == now) {
    return image.clone();
  }
  let image = full_image(path).map(|full| Arc::new(Picture::at_most(full, THUMB_PIXELS)));
  held.insert(path.to_path_buf(), (now, image.clone()));
  image
}

pub(crate) fn decoded(paths: Vec<PathBuf>) -> Vec<Screen> {
  paths.into_iter().map(|path| Screen { image: thumbnail_of(&path), path }).collect()
}

/// The pictures of each step that has any.
pub(crate) fn shown(view: &View) -> Vec<(usize, Vec<Screen>)> {
  let View::Saga { status, .. } = view else { return Vec::new() };
  let pictured = status.chapters.iter().filter(|line| !line.pictures.is_empty());
  pictured.map(|line| (line.number, decoded(line.pictures.clone()))).collect()
}

pub(crate) fn with_screens(rows: Vec<ListRow>, screens: &[(usize, Vec<Screen>)]) -> Vec<ListRow> {
  let found = |number: usize| screens.iter().find(|(step, paths)| *step == number && !paths.is_empty());
  let mut placed = Vec::with_capacity(rows.len());
  let mut pending: Option<&(usize, Vec<Screen>)> = None;
  for row in rows {
    if row.heads()
      && let Some((number, paths)) = pending.take()
    {
      placed.push(ListRow::Screens(*number, paths.clone()));
    }
    let starts = match &row {
      ListRow::Step(line) => found(line.number),
      _ => None,
    };
    let buttons = match &row {
      ListRow::Buttons(number) => pending.filter(|(step, _)| step == number),
      _ => None,
    };
    placed.push(row);
    if let Some((number, paths)) = buttons {
      placed.push(ListRow::Screens(*number, paths.clone()));
      pending = None;
    }
    if starts.is_some() {
      pending = starts;
    }
  }
  if let Some((number, paths)) = pending {
    placed.push(ListRow::Screens(*number, paths.clone()));
  }
  placed
}

const THUMB_WIDTH: f32 = 160.;

fn caption(path: &Path) -> AnyElement {
  div().w(px(THUMB_WIDTH)).text_xs().font_family(MONO_FAMILY).text_color(rgb(MUTED)).child(file_name::cut(shown_name(path))).into_any_element()
}

fn thumbnail(screen: &Screen) -> AnyElement {
  let frame = div().w(px(THUMB_WIDTH)).h(px(90.)).overflow_hidden().bg(rgb(PANEL)).border_1().border_color(rgb(LINE));
  match &screen.image {
    Some(image) => frame.child(picture::shown(image.clone())).into_any_element(),
    None => frame.p(px(6.)).text_xs().text_color(rgb(MUTED)).child(undecodable(&screen.path)).into_any_element(),
  }
}

pub(crate) fn screens_strip(step: usize, screens: &[Screen], on_open: Open) -> AnyElement {
  let thumbs = screens.iter().enumerate().map(|(place, screen)| {
    let open = on_open.clone();
    div()
      .id(("screen", place))
      .debug_selector(move || format!("screen-thumb-{}", place))
      .flex()
      .flex_col()
      .gap(px(4.))
      .cursor_pointer()
      .child(thumbnail(screen))
      .child(caption(&screen.path))
      .on_click(move |_, window, cx| open(place, window, cx))
  });
  let label = div().text_sm().text_color(rgb(MUTED)).child("screens");
  div()
    .id(("screens", step))
    .flex()
    .flex_col()
    .gap(px(6.))
    .child(label)
    .child(div().flex().flex_row().flex_wrap().gap(px(10.)).children(thumbs))
    .into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::parse::Label;
  use gpui::{Modifiers, Render};
  use std::cell::Cell;

  #[test]
  fn a_screen_is_shown_under_its_file_name() {
    assert_eq!(shown_name(std::path::Path::new("/p/.saga/screens/band.png")), "band.png");
  }

  #[test]
  fn a_screen_that_cannot_be_decoded_reads_cannot_show_its_file() {
    assert_eq!(undecodable(std::path::Path::new("/p/.saga/screens/band.png")), "cannot show band.png");
  }

  fn line(number: usize, label: Label) -> crate::parse::ChapterLine {
    crate::parse::ChapterLine {
      number,
      ..crate::fixtures::chapter(label, 0)
    }
  }

  fn finding() -> crate::parse::Step {
    crate::parse::Step {
      label: crate::parse::StepLabel::Answered,
      title: "a finding".into(),
    }
  }

  #[test]
  fn a_waiting_step_s_screens_sit_right_under_its_buttons() {
    let screens = decoded(vec![PathBuf::from("/p/.saga/screens/a.png")]);
    let rows = vec![
      ListRow::Step(line(3, Label::Waiting)),
      ListRow::Buttons(3),
      ListRow::Detail(finding()),
      ListRow::Step(line(5, Label::Waiting)),
      ListRow::Buttons(5),
    ];

    let placed = with_screens(rows, &[(3, screens.clone()), (5, Vec::new())]);

    let expected = vec![
      ListRow::Step(line(3, Label::Waiting)),
      ListRow::Buttons(3),
      ListRow::Screens(3, screens),
      ListRow::Detail(finding()),
      ListRow::Step(line(5, Label::Waiting)),
      ListRow::Buttons(5),
    ];
    assert_eq!(placed, expected);
  }

  #[test]
  fn a_passed_step_s_screens_sit_after_its_rounds_before_the_next_step() {
    let screens = decoded(vec![PathBuf::from("/p/.saga/screens/a.png")]);
    let rows = vec![ListRow::Step(line(3, Label::Passed)), ListRow::Detail(finding()), ListRow::Step(line(4, Label::Passed))];

    let placed = with_screens(rows, &[(3, screens.clone())]);

    let expected = vec![ListRow::Step(line(3, Label::Passed)), ListRow::Detail(finding()), ListRow::Screens(3, screens), ListRow::Step(line(4, Label::Passed))];
    assert_eq!(placed, expected);
  }

  #[test]
  fn the_last_step_s_screens_close_the_list() {
    let screens = decoded(vec![PathBuf::from("/p/.saga/screens/a.png")]);

    let placed = with_screens(vec![ListRow::Step(line(7, Label::Passed))], &[(7, screens.clone())]);

    assert_eq!(placed, vec![ListRow::Step(line(7, Label::Passed)), ListRow::Screens(7, screens)]);
  }

  #[test]
  fn each_step_with_pictures_shows_them_and_one_without_shows_none() {
    let mut pictured = line(3, Label::Passed);
    pictured.pictures = vec![PathBuf::from("/p/a.png"), PathBuf::from("/p/b.png")];

    let found = shown(&crate::fixtures::asked_view(vec![line(2, Label::Passed), pictured]));

    let paths: Vec<(usize, Vec<PathBuf>)> = found.into_iter().map(|(number, screens)| (number, screens.into_iter().map(|screen| screen.path).collect())).collect();
    assert_eq!(paths, [(3, vec![PathBuf::from("/p/a.png"), PathBuf::from("/p/b.png")])]);
  }

  #[test]
  fn a_thumbnail_is_at_most_twice_the_thumb_width_and_opening_it_reads_it_whole() {
    let pixels = image::RgbaImage::from_pixel(1000, 500, image::Rgba([10, 20, 30, 255]));
    let path = std::env::temp_dir().join(format!("saga-window-thumb-{}.png", std::process::id()));
    pixels.save(&path).unwrap();

    let thumbs = decoded(vec![path.clone()]);
    let whole = decode(&path);

    let width = |screens: &[Screen]| screens[0].image.as_ref().map(|image| image.size().width);
    assert_eq!(width(&thumbs), Some(px(THUMB_PIXELS as f32)));
    assert_eq!(whole.map(|image| image.size().width), Some(px(1000.)));
  }

  fn written(name: &str, bytes: &[u8]) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("saga-window-screens-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
  }

  const DOT: &[u8] = include_bytes!("../tests/fixtures/dot.png");

  struct Shown(Rc<dyn Fn() -> AnyElement>);

  impl Render for Shown {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      (self.0)()
    }
  }

  fn draw(cx: &mut gpui::TestAppContext, element: Rc<dyn Fn() -> AnyElement>) -> &mut gpui::VisualTestContext {
    let (_, cx) = cx.add_window_view(|_, _| Shown(element));
    cx.run_until_parked();
    cx
  }

  #[gpui::test]
  fn a_picture_opens_on_a_click_while_another_step_s_pictures_show_beside_it(cx: &mut gpui::TestAppContext) {
    let screens = decoded(vec![written("one.png", DOT)]);
    let opened = Rc::new(std::cell::RefCell::new(Vec::new()));
    let counted = opened.clone();
    let cx = draw(
      cx,
      Rc::new(move || {
        let strip = |step: usize| {
          let counted = counted.clone();
          let strip = screens_strip(step, &screens, Rc::new(move |_, _, _| counted.borrow_mut().push(step)));
          div().debug_selector(move || format!("strip-{}", step)).child(strip)
        };
        div().flex().flex_col().children([strip(3), strip(7), strip(9)]).into_any_element()
      }),
    );

    for step in ["strip-3", "strip-7", "strip-9"] {
      let bounds = cx.debug_bounds(step).unwrap();
      cx.simulate_click(gpui::point(bounds.left() + px(20.), bounds.bottom() - px(40.)), Modifiers::none());
    }

    assert_eq!(*opened.borrow(), vec![3, 7, 9]);
  }

  #[gpui::test]
  fn a_held_row_draws_a_thumbnail_per_screen_and_a_click_opens_the_one_clicked(cx: &mut gpui::TestAppContext) {
    let screens = decoded(vec![written("one.png", DOT), written("two.png", DOT)]);
    let opened = Rc::new(Cell::new(None));
    let counted = opened.clone();
    let cx = draw(
      cx,
      Rc::new(move || {
        let counted = counted.clone();
        screens_strip(1, &screens, Rc::new(move |place, _, _| counted.set(Some(place))))
      }),
    );
    let first = cx.debug_bounds("screen-thumb-0");
    let second = cx.debug_bounds("screen-thumb-1");

    if let Some(bounds) = second {
      cx.simulate_click(bounds.center(), Modifiers::none());
    }

    assert!(first.is_some() && second.is_some(), "{:?} {:?}", first, second);
    assert_eq!(opened.get(), Some(1));
  }

  #[test]
  fn a_png_decodes_and_a_file_holding_only_its_signature_does_not() {
    let shown = written("decodes.png", DOT);
    let corrupt = written("corrupt.png", &DOT[..12]);

    assert!(decode(&shown).is_some());
    assert!(decode(&corrupt).is_none());
  }
}
