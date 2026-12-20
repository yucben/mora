// Keep positions, drafts and display preferences in the current web profile.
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
    const parts = [clip.id, clip.source, seg.original_start_ms, seg.original_end_ms, seg.text];
    // Preserve the original key for libraries created before revisions.
    if (seg.revision) parts.push(seg.revision);
    return JSON.stringify(parts);
  }

  // Browsing the library changes the startup screen, not the last practice.
  function lastStudy(id) {
    const saved = read('position.' + id);
    const study = saved?.stage === 1 ? saved.lastStudy : saved;
    if (!study || ![2, 3, 4].includes(study.stage) || typeof study.anchor !== 'string') return null;
    return study;
  }

  function snapshotClips(ids) {
    // A failed write can leave an in-memory edit shadowing a different saved value.
    const clips = new Map();
    for (const id of ids) clips.set(id, { pending: new Map(), stored: new Map() });

    function add(source, name, raw) {
      if (raw == null) return;
      let id;
      try {
        if (name === 'active') id = JSON.parse(raw);
        else if (/^(position|title|favorite)\./.test(name)) id = name.slice(name.indexOf('.') + 1);
        else if (name.startsWith('draft.')) {
          const anchor = JSON.parse(name.slice('draft.'.length));
          if (Array.isArray(anchor)) id = anchor[0];
        }
      } catch {
        return;
      }
      clips.get(id)?.[source].set(name, raw);
    }

    for (const [name, value] of memory) add('pending', name, JSON.stringify(value));
    if (prefix) {
      try {
        for (let i = 0; i < localStorage.length; i++) {
          const key = localStorage.key(i);
          if (key?.startsWith(prefix)) add('stored', key.slice(prefix.length), localStorage.getItem(key));
        }
      } catch {
        // Without a complete snapshot, keep persistent records intact.
        for (const clip of clips.values()) clip.stored = null;
        warnOnce();
      }
    }
    return clips;
  }

  function forgetUnchanged(before, current, remove) {
    const changed = [...current].some(([name, raw]) => before.get(name) !== raw);
    for (const [name, raw] of current) {
      if (before.get(name) !== raw) continue;
      if (changed && !name.startsWith('draft.')) continue;
      remove(name, raw);
    }
  }

  return {
    lastClip(clips) {
      const id = read('active');
      return clips.find(c => c.id === id);
    },
    title(clip) {
      const value = read('title.' + clip.id);
      return (typeof value === 'string' && value.trim()) || clip.title || clip.id;
    },
    rename(clip, title) {
      write('title.' + clip.id, title === clip.title ? null : title.trim() || null);
    },
    isFavorite(id) {
      return read('favorite.' + id) === true;
    },
    setFavorite(id, favorite) {
      write('favorite.' + id, favorite || null);
    },
    lastStudy,
    position(clip, practice = false) {
      const saved = practice ? lastStudy(clip.id) : read('position.' + clip.id);
      if (!saved || ![1, 2, 3, 4].includes(saved.stage)) return null;
      const index = clip.segments.findIndex(s => anchor(clip, s) === saved.anchor);
      return index < 0 ? null : { index, stage: saved.stage };
    },
    remember(clip, seg, stage) {
      if (!clip || !seg) return;
      const position = { anchor: anchor(clip, seg), stage };
      if (stage === 1) position.lastStudy = lastStudy(clip.id);
      else {
        position.at = Date.now();
        position.startMs = seg.original_start_ms;
      }
      write('position.' + clip.id, position);
      write('active', clip.id);
    },
    snapshotClips,
    forgetClips(removed, before) {
      // A new import can reuse the same ID, sentence and position before DELETE returns.
      for (const [id, current] of snapshotClips(removed)) {
        const old = before.get(id);
        if (!old) continue;
        forgetUnchanged(old.pending, current.pending, name => memory.delete(name));
        if (!old.stored || !current.stored) continue;
        forgetUnchanged(old.stored, current.stored, (name, raw) => {
          try {
            const key = prefix + name;
            if (localStorage.getItem(key) === raw) localStorage.removeItem(key);
          } catch {
            warnOnce();
          }
        });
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
