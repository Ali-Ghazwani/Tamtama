import { describe, it, expect, beforeEach, vi } from 'vitest';

// Correct a recent take inside Tamtama and learn its terms (product decision
// 2026-10): learning happens ONLY when the user corrects text here. Nothing
// is added to the vocabulary without an explicit click on Add.

const DOM = `
  <div id="recent-empty"></div>
  <div id="recent-list"></div>
  <div id="toast-stack"></div>
  <textarea id="cfg-stt-vocabulary"></textarea>
  <div id="savebar-voice"><button class="btn-save"></button><button class="btn-discard"></button></div>
`;

const TAKES = [
  { id: 'r1', text: 'أضف سوبابيس للمشروع', transcript: 'أضف سوبابيس للمشروع', mode: 'raw', timestamp: '10:00' },
  { id: 'r2', text: 'نص ثاني', transcript: 'نص ثاني', mode: 'raw', timestamp: '09:00' },
];

describe('correct a recent take and learn its terms', () => {
  let recents;
  let settings;
  let store;
  let calls;
  let replies;

  beforeEach(async () => {
    vi.resetModules();
    document.body.innerHTML = DOM;
    calls = [];
    replies = {};
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, args) => {
          calls.push({ cmd, args });
          if (cmd in replies) {
            const reply = replies[cmd];
            if (reply instanceof Error) throw reply;
            return reply;
          }
          return null;
        },
      },
      event: { emit: async () => {}, listen: async () => () => {} },
    };
    const i18n = await import('../../src/i18n/index.js');
    i18n.setLocale('en');
    store = await import('../../src/core/store.js');
    store.setState({ config: { voice: { sttVocabulary: ['API'] } } });
    recents = await import('../../src/panel/recents.js');
    settings = await import('../../src/panel/views/settings.js');
    recents.applyRecentsFromConfig({ recents: TAKES });
  });

  const rows = () => [...document.querySelectorAll('#recent-list .r-item')];
  const row = (i = 0) => rows()[i];
  const invokedWith = (cmd) => calls.filter((c) => c.cmd === cmd);
  const openEditor = (i = 0) => {
    row(i).querySelector('.btn-correct-recent').click();
    return row(i).querySelector('.r-edit-input');
  };
  const type = (input, value) => {
    input.value = value;
    input.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const save = async (i = 0) => {
    row(i).querySelector('.r-save').click();
    await vi.waitFor(() => expect(row(i).querySelector('.r-editor')).toBeNull());
  };
  const toasts = () => [...document.querySelectorAll('#toast-stack .toast')].map((t) => t.textContent);

  it('every row has a Correct button next to Copy, and no editor until it is pressed', () => {
    expect(rows()).toHaveLength(2);
    for (const r of rows()) {
      expect(r.querySelector('.btn-correct-recent')?.textContent).toBe('Correct');
      expect(r.querySelector('.btn-copy-recent')).toBeTruthy();
      expect(r.querySelector('.r-editor')).toBeNull();
    }
  });

  it('Correct opens an editor prefilled with the row text, with Save and Cancel', () => {
    const input = openEditor(0);
    expect(input.tagName).toBe('TEXTAREA');
    expect(input.value).toBe('أضف سوبابيس للمشروع');
    expect(row(0).querySelector('.r-save').textContent).toBe('Save');
    expect(row(0).querySelector('.r-cancel').textContent).toBe('Cancel');
    expect(row(1).querySelector('.r-editor'), 'other rows are untouched').toBeNull();
    expect(calls).toEqual([]);
  });

  it('Save calls correct_recent with the row id and the new text, and the row shows it', async () => {
    const input = openEditor(0);
    type(input, '  أضف Supabase للمشروع  ');
    await save(0);

    expect(invokedWith('correct_recent')).toEqual([
      { cmd: 'correct_recent', args: { id: 'r1', text: 'أضف Supabase للمشروع' } },
    ]);
    expect(row(0).querySelector('.r-txt').textContent).toBe('أضف Supabase للمشروع');
    expect(row(0).querySelector('.r-txt').hidden).toBe(false);
  });

  it('Copy returns the corrected text after a Save', async () => {
    type(openEditor(0), 'أضف Supabase للمشروع');
    await save(0);
    row(0).querySelector('.btn-copy-recent').click();
    await vi.waitFor(() => expect(invokedWith('write_clipboard')).toHaveLength(1));
    expect(invokedWith('write_clipboard')[0].args).toEqual({ text: 'أضف Supabase للمشروع' });
  });

  it('shows checked chips for the new terms and adds nothing until Add is pressed', async () => {
    type(openEditor(0), 'أضف Supabase و FastAPI للمشروع');
    await save(0);

    const chips = [...row(0).querySelectorAll('.r-chip')];
    expect(chips.map((c) => c.textContent)).toEqual(['Supabase', 'FastAPI']);
    expect(chips.every((c) => c.querySelector('input').checked)).toBe(true);
    expect(row(0).querySelector('.r-add-terms')).toBeTruthy();
    expect(invokedWith('add_vocabulary_terms')).toEqual([]);
  });

  it('shows no chips when the correction has no new Latin term', async () => {
    // Feature B: a one-word Arabic fix may be proposed now, unless common.
    type(openEditor(1), 'نص هنا');
    await save(1);
    expect(invokedWith('correct_recent')).toHaveLength(1);
    expect(row(1).querySelector('.r-terms')).toBeNull();
  });

  it('does not suggest a term the vocabulary already holds (case-insensitive)', async () => {
    type(openEditor(1), 'نص ثاني api');
    await save(1);
    expect(row(1).querySelector('.r-terms')).toBeNull();
  });

  it('with no stored list every new Latin term is offered (no prefilled vocabulary)', async () => {
    // Decision 2026-10-10: the vocabulary starts empty, so words the
    // old prefilled list held ("API", "commit") are suggested like any other.
    store.setState({ config: { voice: {} } });
    type(openEditor(1), 'نص API ثاني commit');
    await save(1);
    const chips = [...row(1).querySelectorAll('.r-chip')];
    expect(chips.map((c) => c.textContent)).toEqual(['API', 'commit']);
  });

  it('Add sends only the checked terms and reports how many were added (singular for one)', async () => {
    type(openEditor(0), 'أضف Supabase و FastAPI للمشروع');
    await save(0);
    replies.add_vocabulary_terms = ['FastAPI'];

    const [supabase] = row(0).querySelectorAll('.r-chip input');
    supabase.checked = false;
    supabase.dispatchEvent(new Event('change', { bubbles: true }));
    row(0).querySelector('.r-add-terms').click();

    await vi.waitFor(() => expect(invokedWith('add_vocabulary_terms')).toHaveLength(1));
    expect(invokedWith('add_vocabulary_terms')[0].args).toEqual({ terms: ['FastAPI'] });
    await vi.waitFor(() => expect(toasts().join(' ')).toContain('1 term added'));
    expect(row(0).querySelector('.r-terms'), 'the chips go away after Add').toBeNull();
  });

  it('Add with every chip unchecked calls nothing', async () => {
    type(openEditor(0), 'أضف Supabase للمشروع');
    await save(0);
    const [only] = row(0).querySelectorAll('.r-chip input');
    only.checked = false;
    only.dispatchEvent(new Event('change', { bubbles: true }));
    row(0).querySelector('.r-add-terms').click();
    await Promise.resolve();
    expect(invokedWith('add_vocabulary_terms')).toEqual([]);
  });

  it('says the vocabulary is full when the backend adds nothing', async () => {
    type(openEditor(0), 'أضف Supabase للمشروع');
    await save(0);
    replies.add_vocabulary_terms = [];
    row(0).querySelector('.r-add-terms').click();
    await vi.waitFor(() => expect(toasts().join(' ')).toContain('Vocabulary is full'));
    expect(toasts().join(' ')).not.toContain('terms added');
  });

  it('a new take arriving while a row is being corrected keeps the open editor and its draft', () => {
    type(openEditor(1), 'مسودة لم تحفظ');
    const NEW = { id: 'r0', text: 'تسجيل جديد', transcript: 'تسجيل جديد', mode: 'raw', timestamp: '11:00' };
    recents.applyRecentsFromConfig({ recents: [NEW, ...TAKES] });
    expect(rows()).toHaveLength(3);
    // 'r2' moved from index 1 to 2; its editor and draft followed it.
    expect(row(2).querySelector('.r-edit-input')?.value).toBe('مسودة لم تحفظ');
    expect(row(0).querySelector('.r-editor')).toBeNull();
    expect(row(1).querySelector('.r-editor')).toBeNull();
  });

  it('the draft is dropped when its take is no longer in the list', () => {
    type(openEditor(1), 'مسودة');
    recents.applyRecentsFromConfig({ recents: [TAKES[0]] });
    expect(rows()).toHaveLength(1);
    expect(document.querySelector('#recent-list .r-editor')).toBeNull();
  });

  it('Cancel restores the row and calls nothing', () => {
    const input = openEditor(0);
    type(input, 'نص مختلف تماما Cursor');
    row(0).querySelector('.r-cancel').click();

    expect(row(0).querySelector('.r-editor')).toBeNull();
    expect(row(0).querySelector('.r-txt').textContent).toBe('أضف سوبابيس للمشروع');
    expect(row(0).querySelector('.r-txt').hidden).toBe(false);
    expect(row(0).querySelector('.r-terms')).toBeNull();
    expect(calls).toEqual([]);
  });

  it('Escape cancels like the Cancel button', () => {
    const input = openEditor(0);
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(row(0).querySelector('.r-editor')).toBeNull();
    expect(calls).toEqual([]);
  });

  // DSS-04: the editor and the IPC call never carry more than the 4000
  // characters a row can display.
  it('the editor textarea caps input at 4000 characters', () => {
    expect(openEditor(0).maxLength).toBe(4000);
  });

  it('Save of a 10,000-character paste sends exactly 4000 characters', async () => {
    type(openEditor(0), `${'a'.repeat(9999)}b`);
    await save(0);
    const sent = invokedWith('correct_recent');
    expect(sent).toHaveLength(1);
    expect(sent[0].args.id).toBe('r1');
    expect(sent[0].args.text).toBe('a'.repeat(4000));
    expect(row(0).querySelector('.r-txt').textContent).toBe('a'.repeat(4000));
  });

  it('a paste is clipped by characters, not UTF-16 halves of an emoji', async () => {
    type(openEditor(0), '😀'.repeat(5000));
    await save(0);
    const text = invokedWith('correct_recent')[0].args.text;
    expect([...text]).toHaveLength(4000);
    expect(text).toBe('😀'.repeat(4000));
  });

  it('a 10,000-character paste of words saves without hanging the suggestions', async () => {
    const start = performance.now();
    type(openEditor(0), Array.from({ length: 5000 }, (_, i) => `w${i}`).join(' '));
    await save(0);
    expect(performance.now() - start).toBeLessThan(2000);
    expect(invokedWith('correct_recent')).toHaveLength(1);
  });

  it('saving blank or unchanged text calls nothing', () => {
    type(openEditor(0), '   ');
    row(0).querySelector('.r-save').click();
    expect(row(0).querySelector('.r-editor'), 'blank keeps the editor open').toBeTruthy();

    type(row(0).querySelector('.r-edit-input'), 'أضف سوبابيس للمشروع');
    row(0).querySelector('.r-save').click();
    expect(row(0).querySelector('.r-editor'), 'unchanged closes the editor').toBeNull();
    expect(calls).toEqual([]);
  });

  it('a failed Save keeps the editor and the old text, and shows the error', async () => {
    replies.correct_recent = new Error('That recent take no longer exists.');
    type(openEditor(0), 'أضف Supabase للمشروع');
    row(0).querySelector('.r-save').click();

    await vi.waitFor(() => expect(toasts().join(' ')).toContain('no longer exists'));
    expect(row(0).querySelector('.r-editor')).toBeTruthy();
    expect(row(0).querySelector('.r-save').disabled).toBe(false);
    expect(row(0).querySelector('.r-txt').textContent).toBe('أضف سوبابيس للمشروع');
    expect(row(0).querySelector('.r-terms')).toBeNull();
  });

  it('adding terms while Settings has unsaved edits appends them to the vocabulary box', async () => {
    store.setState({ config: { voice: { sttVocabulary: ['API'] } } });
    settings.initSettings();
    const box = document.getElementById('cfg-stt-vocabulary');
    box.value = 'API\nVite';
    box.dispatchEvent(new Event('input'));
    expect(settings.hasUnsavedChanges()).toBe(true);

    type(openEditor(0), 'أضف Supabase و vite للمشروع');
    await save(0);
    replies.add_vocabulary_terms = ['Supabase', 'vite'];
    row(0).querySelector('.r-add-terms').click();

    await vi.waitFor(() => expect(box.value).toBe('API\nVite\nSupabase'));
    expect(settings.hasUnsavedChanges(), 'still the user\'s staged edit').toBe(true);
  });

  it('with no unsaved edits the box is left to the config refresh', async () => {
    store.setState({ config: { voice: { sttVocabulary: ['API'] } } });
    settings.initSettings();
    const box = document.getElementById('cfg-stt-vocabulary');
    expect(settings.hasUnsavedChanges()).toBe(false);

    type(openEditor(0), 'أضف Supabase للمشروع');
    await save(0);
    replies.add_vocabulary_terms = ['Supabase'];
    row(0).querySelector('.r-add-terms').click();
    await vi.waitFor(() => expect(invokedWith('add_vocabulary_terms')).toHaveLength(1));
    await vi.waitFor(() => expect(toasts().join(' ')).toContain('1 term added'));
    expect(box.value).toBe('API');
  });
  it('a correction that completed a rule says so, and Undo removes the rule (feature B)', async () => {
    store.setState({
      config: { voice: { sttVocabulary: ['API'], replacements: [{ from: 'سوبابيس', to: 'Supabase', enabled: true }] } },
    });
    replies.correct_recent = [{ from: 'سوبابيس', to: 'Supabase', enabled: true }];
    replies.update_config = { voice: { replacements: [] } };
    type(openEditor(0), 'أضف Supabase للمشروع');
    await save(0);
    const learned = [...document.querySelectorAll('#toast-stack .toast')].find((t) =>
      t.textContent.includes('Correction learned'));
    expect(learned?.textContent).toContain('"سوبابيس" to "Supabase"');
    learned.querySelector('.toast-action').click();
    await vi.waitFor(() => expect(invokedWith('update_config')).toHaveLength(1));
    expect(invokedWith('update_config')[0].args.patch).toEqual({ voice: { replacements: [] } });
  });

  it('a correction that only counted a pair shows no learned toast (feature B)', async () => {
    replies.correct_recent = [];
    type(openEditor(0), 'أضف Supabase للمشروع');
    await save(0);
    expect(toasts().some((t) => t.includes('Correction learned'))).toBe(false);
  });
});

describe('appendVocabularyToBox', () => {
  let settings;

  beforeEach(async () => {
    vi.resetModules();
    document.body.innerHTML = DOM;
    window.__TAURI__ = {
      core: { invoke: async () => null },
      event: { emit: async () => {}, listen: async () => () => {} },
    };
    const store = await import('../../src/core/store.js');
    store.setState({ config: { voice: { sttVocabulary: [] } } });
    settings = await import('../../src/panel/views/settings.js');
    settings.initSettings();
  });

  const box = () => document.getElementById('cfg-stt-vocabulary');
  const makeDirty = (value) => {
    box().value = value;
    box().dispatchEvent(new Event('input'));
  };

  it('starts a fresh line even when the box has no trailing newline, and skips existing terms', () => {
    makeDirty('React,Vue');
    settings.appendVocabularyToBox(['vue', 'Svelte', ' Svelte ', '']);
    expect(box().value).toBe('React,Vue\nSvelte');
  });

  it('fills an emptied box without a leading blank line', () => {
    makeDirty('   \n');
    settings.appendVocabularyToBox(['Supabase']);
    expect(box().value).toBe('Supabase');
  });

  it('does nothing when every term is already there', () => {
    makeDirty('Supabase\n');
    settings.appendVocabularyToBox(['SUPABASE']);
    expect(box().value).toBe('Supabase\n');
  });

  it('does nothing when the page has no unsaved edits or the box is missing', () => {
    box().value = 'API';
    settings.appendVocabularyToBox(['Supabase']);
    expect(box().value).toBe('API');
    makeDirty('API');
    box().remove();
    expect(() => settings.appendVocabularyToBox(['Supabase'])).not.toThrow();
  });
});
