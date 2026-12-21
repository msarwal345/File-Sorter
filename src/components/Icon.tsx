// Small stroke icons (24x24 grid). Category icons are keyed by the `icon` field
// in shared/default-categories.json.
const PATHS: Record<string, string> = {
  doc: "M7 3h7l5 5v13H7zM14 3v5h5M10 13h6M10 17h6",
  sheet: "M4 5h16v14H4zM4 10h16M4 15h16M10 5v14",
  slides: "M3 4h18v12H3zM12 16v4M8 20h8M7 8h6",
  image: "M4 5h16v14H4zM8 10a1.5 1.5 0 1 0 0-.01M20 16l-5-5-9 8",
  video: "M3 6h13v12H3zM16 10l5-3v10l-5-3",
  audio: "M9 18V5l11-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0M20 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0",
  archive: "M4 4h16v4H4zM5 8v12h14V8M10 12h4",
  code: "M8 8l-4 4 4 4M16 8l4 4-4 4M13 6l-2 12",
  app: "M4 4h16v16H4zM4 9h16M8 6.5h.01M11 6.5h.01",
  font: "M5 20L11 4h2l6 16M8 14h8",
  disk: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M12 10a2 2 0 1 0 0 4 2 2 0 0 0 0-4",
  cube: "M12 3l8 4.5v9L12 21l-8-4.5v-9zM12 12l8-4.5M12 12v9M12 12L4 7.5",
  book: "M4 4h6a3 3 0 0 1 3 3v13a2 2 0 0 0-2-2H4zM20 4h-5a2 2 0 0 0-2 2",
  other: "M6 3h8l4 4v14H6zM10 12a2 2 0 1 1 3 1.7c-.6.4-1 .8-1 1.3M12 18h.01",
  folder: "M3 6h6l2 2h10v11H3z",
  history: "M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5M12 7v5l3 2",
  settings: "M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6M19 12l2-1-1-3-2 .2-1.3-1.5.3-2-3-1-1 1.8h-2L9 3l-3 1 .3 2L5 7.2 3 7l-1 3 2 1v2l-2 1 1 3 2-.2 1.3 1.5L6 20l3 1 1-1.8h2l1 1.8 3-1-.3-2 1.3-1.3 2 .2 1-3-2-1z",
  sort: "M4 6h16M7 12h10M10 18h4",
  check: "M5 12l5 5L20 7",
  x: "M6 6l12 12M18 6L6 18",
  alert: "M12 4l9 16H3zM12 10v4M12 17h.01",
  undo: "M9 14L4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3",
  search: "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14M20 20l-4-4",
  plus: "M12 5v14M5 12h14",
  trash: "M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3",
  upload: "M12 16V4M7 9l5-5 5 5M4 20h16",
  flask: "M9 3h6M10 3v6L4 19a1.5 1.5 0 0 0 1.3 2h13.4A1.5 1.5 0 0 0 20 19l-6-10V3",
};

export function Icon({ name, size = 20, label }: { name: string; size?: number; label?: string }) {
  const d = PATHS[name] ?? PATHS.other;
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.8}
      strokeLinecap="round"
      strokeLinejoin="round"
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      focusable="false"
    >
      <path d={d} />
    </svg>
  );
}
