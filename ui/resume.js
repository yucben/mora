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
      // Keep only unsaved edits in memory so writes from other windows are visible.
      memory.delete(name);
    } catch {
      warnOnce();
    }
  }

  // Sequential segment ids can change after transcription fills an earlier gap.
  // Never attach a draft to a different sentence after a split or correction.
  function anchor(clip, seg) {
    return JSON.stringify([clip.id, clip.source, seg.original_start_ms, seg.original_end_ms, seg.text]);
  }

  function snapshotClips(ids) {
    const clips = new Map();
    const active = read('active');
    for (const id of ids) {
      const position = read('position.' + id);
      clips.set(id, { active: active === id, position: position && JSON.stringify(position), drafts: new Map() });
    }

    // Include drafts from earlier transcript revisions, even if never opened here.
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
      try {
        const anchor = JSON.parse(name.slice('draft.'.length));
        if (Array.isArray(anchor)) clips.get(anchor[0])?.drafts.set(name, read(name));
      } catch {
        // Ignore malformed draft keys.
      }
    }
    return clips;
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
    snapshotClips,
    forgetClips(removed, before) {
      // A new import can reuse the same ID, sentence and position before DELETE returns.
      for (const [id, current] of snapshotClips(removed)) {
        const old = before.get(id);
        if (!old) continue;
        let changed = old.position !== current.position || (current.active && !old.active);
        for (const [name, text] of current.drafts) {
          if (old.drafts.get(name) === text) write(name, null);
          else changed = true;
        }
        if (!changed) {
          if (current.position) write('position.' + id, null);
          if (current.active) write('active', null);
        }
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
