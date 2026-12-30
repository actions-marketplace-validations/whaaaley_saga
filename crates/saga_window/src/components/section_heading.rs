use crate::style::{AMBER, BLUE, GREEN, LINE, MUTED, RED, SANS_FAMILY};
use gpui::{AnyElement, Div, FontWeight, InteractiveElement, ParentElement, Rgba, Styled, div, linear_color_stop, linear_gradient, px, relative, rgb};

const HEADING_SIZE: f32 = 12.;

fn kind_color(name: &str) -> Rgba {
  rgb(match name {
    "blue" => BLUE,
    "green" => GREEN,
    "red" => RED,
    "amber" => AMBER,
    _ => MUTED,
  })
}

pub enum Aside<'a> {
  Kind(&'a (String, String)),
  Names(String),
}

const LINE_FADES: f32 = 0.08;

fn heading_line() -> Div {
  let (clear, whole) = (linear_color_stop(Rgba { a: 0., ..rgb(LINE) }, 0.), linear_color_stop(rgb(LINE), 1.));
  let end = |name: &'static str, angle| div().debug_selector(|| String::from(name)).h_full().w(relative(LINE_FADES)).bg(linear_gradient(angle, clear, whole));
  let line = div().debug_selector(|| String::from("heading-line")).w_full().h(px(1.)).relative().top(px(-1.)).flex();
  line.child(end("heading-fade-left", 90.)).child(div().flex_1().h_full().bg(rgb(LINE))).child(end("heading-fade-right", 270.))
}

pub fn section_heading(title: &str, aside: Option<Aside>, after_rule: Option<AnyElement>, began: Option<u64>, color: Rgba, time_color: Rgba) -> Div {
  let name = title.to_uppercase();
  let named = format!("heading-name {name}");
  let label = div().debug_selector(move || named).flex_none().font_weight(FontWeight::SEMIBOLD).text_color(color).child(name);
  let kind = aside.map(|aside| {
    let slash = div().px_2().text_color(rgb(MUTED)).child("/");
    let named = match aside {
      Aside::Kind((name, tint)) => div().font_weight(FontWeight::SEMIBOLD).text_color(kind_color(tint)).child(name.to_uppercase()),
      Aside::Names(names) => div().font_weight(FontWeight::NORMAL).text_color(rgb(MUTED)).child(names),
    };
    div().flex().flex_none().font_weight(FontWeight::SEMIBOLD).child(slash).child(named)
  });
  let rule = div().flex_1().flex().flex_col().child(heading_line());
  let time = began.map(|began| {
    div()
      .debug_selector(|| String::from("heading-time"))
      .flex_none()
      .pl_3()
      .text_color(time_color)
      .child(lib::local_time::Moment::at(began).to_minute())
  });
  let named = div().flex().pr_3().child(label).children(kind);
  div().flex().items_center().font_family(SANS_FAMILY).text_size(px(HEADING_SIZE)).child(named).child(rule).children(after_rule).children(time)
}
