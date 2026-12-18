// Source-text helpers for the tests that pin a property of the widget by
// matching its code. The widget is split across the files of src/widget/, so a
// check of the form "the widget never contains X" must read all of them, and a
// check about one function reads the module that owns it.
import { readFileSync, readdirSync } from 'node:fs';

const DIR = 'src/widget';

/** The widget's module files, the entry (widget.js) first and the rest by name. */
export function widgetFiles() {
  const names = readdirSync(DIR).filter((f) => f.endsWith('.js')).sort();
  return ['widget.js', ...names.filter((f) => f !== 'widget.js')];
}

/** Text of one widget module, e.g. widgetFile('view.js'). */
export function widgetFile(name) {
  return readFileSync(`${DIR}/${name}`, 'utf8');
}

/** Text of the whole widget: every module of src/widget/ joined. */
export function widgetSource() {
  return widgetFiles().map(widgetFile).join('\n');
}

/**
 * One top-level function of a widget module: from `startMarker` to the first
 * closing brace in column 0 after it. Throws when the marker is missing, so a
 * function that moved cannot turn a text check into one that passes on ''.
 */
export function widgetFunction(file, startMarker) {
  const src = widgetFile(file);
  const start = src.indexOf(startMarker);
  if (start < 0) throw new Error(`${startMarker} not found in ${DIR}/${file}`);
  const end = src.indexOf('\n}\n', start);
  return src.slice(start, end < 0 ? undefined : end + 2);
}
