// Keep only a position and user-authored drafts in the current web profile.
// A library can be switched without changing the desktop WebView origin.
export function studySession(libraryKey, onWriteFailure) {
  const prefix = libraryKey ? 'mora.study.v1.' + libraryKey + '.' : null;
  const memory = new Map();
  let warned = false;

  function read(name) {
    if (memory.has(name)) return memory.get(name);
    if (!prefix) return null;
    try {
      return JSON.parse(localStorage.getItem(prefix + name));
    } catch {
      return null;
    }
  }

  function warnOnce() {
    if (!warned) onWriteFailure?.();
    warned = true;
  }

  function write(name, value) {
    memory.set(name, value);
    if (!prefix) return;
    try {
      if (value === null) localStorage.removeItem(prefix + name);
      else localStorage.setItem(prefix + name, JSON.stringify(value));
    } catch {
      warnOnce();
    }
  }

  // Sequential segment ids can change after transcription fills an earlier gap.
  // Never attach a draft to a different sentence after a split or correction.
  function anchor(clip, seg) {
    return JSON.stringify([clip.id, clip.source, seg.original_start_ms, seg.original_end_ms, seg.text]);
  }

  return {
    lastClip(clips) {
      const id = read('active');
      return clips.find(c => c.id === id);
    },
    position(clip) {
      const saved = read('position.' + clip.id);
      if (!saved || ![1, 2, 3, 4].includes(saved.stage)) return null;
      const index = clip.segments.findIndex(s => anchor(clip, s) === saved.anchor);
      return index < 0 ? null : { index, stage: saved.stage };
    },
    remember(clip, seg, stage) {
      if (!clip || !seg) return;
      write('position.' + clip.id, { anchor: anchor(clip, seg), stage });
      write('active', clip.id);
    },
    forgetClips(removed) {
      if (removed.has(read('active'))) write('active', null);
      for (const id of removed) write('position.' + id, null);

      // Earlier transcript revisions can have drafts outside the current session.
      const names = new Set(memory.keys());
      if (prefix) {
        try {
          for (let i = 0; i < localStorage.length; i++) {
            const key = localStorage.key(i);
            if (key?.startsWith(prefix + 'draft.')) names.add(key.slice(prefix.length));
          }
        } catch {
          warnOnce();
        }
      }
      for (const name of names) {
        if (!name.startsWith('draft.')) continue;
        let anchor;
        try {
          anchor = JSON.parse(name.slice('draft.'.length));
        } catch {
          continue;
        }
        if (Array.isArray(anchor) && removed.has(anchor[0])) write(name, null);
      }
    },
    draft(clip, seg) {
      if (!clip || !seg) return '';
      const text = read('draft.' + anchor(clip, seg));
      return typeof text === 'string' ? text : '';
    },
    saveDraft(clip, seg, text) {
      if (clip && seg) write('draft.' + anchor(clip, seg), text || null);
    },
  };
}
