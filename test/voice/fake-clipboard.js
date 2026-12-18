/**
 * Models the Rust clipboard snapshot contract (2.4 / R-54) for voice tests.
 *
 * `clipboard_snapshot` keeps the current clipboard, a `write_clipboard` tied
 * to a snapshot records what it stored, and `clipboard_restore` puts the
 * snapshot back only while the clipboard still holds that write. Rust
 * compares the clipboard sequence number; a changed value stands in for it
 * here, so a test that sets its clipboard to a "user copy" moves it on.
 *
 * `get`/`set` read and write the test's own clipboard variable.
 */
export function fakeSnapshots(get, set) {
  const snapshots = new Map();
  let nextId = 0;
  const commands = {
    clipboard_snapshot: () => {
      nextId += 1;
      snapshots.set(nextId, { prior: get(), wrote: undefined });
      return { id: nextId, complete: true };
    },
    clipboard_restore: ({ id }) => {
      const snapshot = snapshots.get(id);
      if (!snapshot) return 'gone';
      snapshots.delete(id);
      if (snapshot.wrote === undefined) return 'not_written';
      if (get() !== snapshot.wrote) return 'moved_on';
      set(snapshot.prior);
      return 'restored';
    },
    clipboard_discard: ({ id }) => {
      snapshots.delete(id);
      return null;
    },
  };
  return {
    snapshots,
    /** True when `cmd` is one of the snapshot commands. */
    handles: (cmd) => Object.hasOwn(commands, cmd),
    run: (cmd, args) => commands[cmd](args ?? {}),
    /** Call from the test's write_clipboard mock after it stored the text. */
    recordWrite: (args) => {
      const snapshot = snapshots.get(args?.snapshot);
      if (snapshot) snapshot.wrote = get();
    },
  };
}
