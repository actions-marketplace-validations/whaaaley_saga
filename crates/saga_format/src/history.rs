/// One line of a saga's history: the run, the event's number in it, when it happened in milliseconds since 1970, and what.
pub fn history_line(line: &str) -> Option<(u64, usize, u64, &str)> {
  let mut fields = line.splitn(4, ' ');
  Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?, fields.next()?.parse().ok()?, fields.next()?))
}

/// The lines written to their end, since a last one without it may still grow.
pub fn whole_lines(history: &str) -> impl Iterator<Item = &str> {
  history.split_inclusive('\n').filter(|line| line.ends_with('\n')).map(|line| line.trim_end_matches('\n'))
}
