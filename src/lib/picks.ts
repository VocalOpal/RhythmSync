// Sorting and pattern filtering for planned playlist picks (Training → Today / Playlists).
import type { PlannedItem } from "./api.ts";

export type PickSort = "recommended" | "easiest" | "hardest" | "pattern";

export const PICK_SORTS: { value: PickSort; label: string; title: string }[] = [
  { value: "recommended", label: "Recommended", title: "RhythmSync's order (Today's picks ramp from easy to hard)" },
  { value: "easiest", label: "Easiest first", title: "Highest predicted accuracy for you first" },
  { value: "hardest", label: "Hardest first", title: "Lowest predicted accuracy for you first" },
  { value: "pattern", label: "By pattern", title: "Group charts by their main pattern type" },
];

/** Pattern tags present in a list, most common first (ties alphabetical). */
export function patternOptions(items: PlannedItem[]): string[] {
  const counts = new Map<string, number>();
  for (const item of items) {
    for (const tag of item.pattern_tags ?? []) counts.set(tag, (counts.get(tag) ?? 0) + 1);
  }
  return [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).map(([tag]) => tag);
}

function easeKey(item: PlannedItem): [number, number] {
  return [item.predicted_acc, item.p_clear ?? 0];
}

/** Returns a new array; `pattern` (when set) keeps only charts tagged with it. */
export function arrangePicks(items: PlannedItem[], sort: PickSort, pattern: string | null = null): PlannedItem[] {
  const kept = pattern ? items.filter((item) => (item.pattern_tags ?? []).includes(pattern)) : [...items];
  const order = new Map(items.map((item, i) => [item, i]));
  const byPlan = (a: PlannedItem, b: PlannedItem) => (order.get(a) ?? 0) - (order.get(b) ?? 0);
  switch (sort) {
    case "easiest":
    case "hardest": {
      const dir = sort === "easiest" ? -1 : 1;
      return kept.sort((a, b) => {
        const [aa, ac] = easeKey(a);
        const [ba, bc] = easeKey(b);
        return dir * (aa - ba) || dir * (ac - bc) || byPlan(a, b);
      });
    }
    case "pattern": {
      const rank = new Map(patternOptions(kept).map((tag, i) => [tag, i]));
      const main = (item: PlannedItem) => rank.get(item.pattern_tags?.[0] ?? "") ?? Number.MAX_SAFE_INTEGER;
      return kept.sort((a, b) => main(a) - main(b) || byPlan(a, b));
    }
    default:
      return kept.sort(byPlan);
  }
}

const STORAGE_KEY = "rhythmsync.pick_sort";

export function loadPickSort(): PickSort {
  try {
    const v = localStorage.getItem(STORAGE_KEY);
    return PICK_SORTS.some((s) => s.value === v) ? (v as PickSort) : "recommended";
  } catch {
    return "recommended";
  }
}

export function savePickSort(sort: PickSort): void {
  try {
    localStorage.setItem(STORAGE_KEY, sort);
  } catch {
    /* storage unavailable: the choice just isn't remembered */
  }
}
