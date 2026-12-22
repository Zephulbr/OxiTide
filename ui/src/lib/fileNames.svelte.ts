import { api, type IndexedTags } from "./api";
import type { TrackRef } from "./refs";

/// What a file is called in a list: its title, else its file name. Both are tag values (or a
/// user's file name): shown as text only.
export function nameOf(file: Pick<IndexedTags, "title" | "file_name">): string {
  return file.title?.trim() || file.file_name;
}

export interface FileNames {
  /// A ref → its name, `null` when the file could not be read. Absent until read.
  readonly names: Readonly<Record<string, string | null>>;
  /// Reads the names of the refs not read yet (one `local_tags_indexed` for the lot: call it
  /// with a page at a time).
  load(refs: readonly TrackRef[]): Promise<void>;
  /// Forgets what was read (the files were saved, or the list changed).
  clear(): void;
}

/// A cache of file names for the lists of tag health. The report carries refs only, so names
/// are read lazily, a page at a time.
export function createFileNames(
  read: (refs: TrackRef[]) => Promise<IndexedTags[]> = (refs) => api.localTagsIndexed(refs),
): FileNames {
  let names = $state.raw<Record<string, string | null>>({});
  let generation = 0;
  /// Refs whose read has not answered, so rows opened in quick succession do not read a file twice.
  const pending = new Set<string>();

  return {
    get names() {
      return names;
    },
    async load(refs) {
      const wanted = refs.filter((ref) => !(ref in names) && !pending.has(ref));
      if (wanted.length === 0) return;
      const mine = generation;
      for (const ref of wanted) pending.add(ref);
      let files: IndexedTags[] = [];
      try {
        files = await read(wanted);
      } catch {
        // The files stay unnamed; the list words them.
      }
      for (const ref of wanted) pending.delete(ref);
      if (mine !== generation) return;
      const next = { ...names };
      for (const ref of wanted) next[ref] = null;
      for (const file of files) next[file.ref] = nameOf(file);
      names = next;
    },
    clear() {
      generation += 1;
      pending.clear();
      names = {};
    },
  };
}
