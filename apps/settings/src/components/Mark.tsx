// The window's own line icons: the rail's, and the few that stand on their own.
const PATHS: Record<string, string> = {
  home: 'M3 11 12 4l9 7M6 9.5V20h12V9.5',
  themes: 'M12 3a9 9 0 1 0 0 18c1.6 0 2-1.2 1.4-2.3-.7-1.3.2-2.7 1.7-2.7H18a3 3 0 0 0 3-3c0-5.5-4-10-9-10ZM7.5 11.5h.1M11 7.5h.1M15.5 8.5h.1',
  wall: 'M3 5h18v14H3zM3 16l5-5 4 4 3-3 6 5',
  lock: 'M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3',
  size: 'M4 20V10h6v10zM10 20V4h10v16z',
  dock: 'M3 5h18v14H3zM7 15.5h10',
  island: 'M3 5h18v14H3zM9 8h6',
  start: 'M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13ZM15.5 15.5 20 20',
  menu: 'M10.5 3.200A9 9 0 1 1 5 17.600M11.200 8.100a4 4 0 1 1-2.400 6.300M10.500 3.200l.7 4.900M20.900 10.500l-4.900.9M16.800 19.700l-2.500-4.200M5 17.600l3.800-3.200',
  widgets: 'M4 4h7v7H4zM13 4h7v4h-7zM13 10h7v10h-7zM4 13h7v7H4z',
  windows: 'M3 4h13v11H3zM8 15v5h13V9h-5',
  keys: 'M3 6h18v12H3zM7 10h.1M11 10h.1M15 10h.1M8 14h8',
  wheels: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18ZM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6ZM12 3v6M4.5 16.5l5-3M19.5 16.5l-5-3',
  dial: 'M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16ZM12 4v5',
  apps: 'M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z',
  sound: 'M4 9.5h4L13 5v14l-5-4.5H4zM16.5 9a4 4 0 0 1 0 6',
  link: 'M9.5 14.5 14.5 9.5M8 11l-3 3a3.5 3.5 0 0 0 5 5l3-3M16 13l3-3a3.5 3.5 0 0 0-5-5l-3 3',
  mods: 'M14.5 5.5a4 4 0 0 0-5 5L4 16v4h4l5.5-5.5a4 4 0 0 0 5-5L15.5 12 12 8.5z',
  app: 'M19.5 14.5A8 8 0 0 1 9.5 4.5a8 8 0 1 0 10 10Z',
  light: 'M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8ZM12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.300l1.4 1.400M17.3 17.300l1.4 1.400M18.7 5.300l-1.4 1.400M6.7 17.300l-1.4 1.4',
  dark: 'M19.5 14.500A8 8 0 0 1 9.5 4.500a8 8 0 1 0 10 10Z',
  both: 'M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16ZM12 4v16M14.5 5v14M17 6.800v10.400M19 9v6',
  search: 'M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13ZM15.5 15.5 20 20',
  go: 'm9 5 7 7-7 7',
  back: 'm15 5-7 7 7 7',
  down: 'm5 9 7 7 7-7',
  min: 'M5 12h14',
  x: 'm6 6 12 12M18 6 6 18',
  tick: 'm5 12 5 5 9-10',
  play: 'M7 5v14l12-7z',
  plus: 'M12 5v14M5 12h14',
}

export function Mark(props: { name: string; size?: number; weight?: number; class?: string }) {
  return (
    <svg class={`mark ${props.class ?? ''}`} aria-hidden="true" width={props.size ?? 18} height={props.size ?? 18} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width={props.weight ?? 1.6} stroke-linecap="round" stroke-linejoin="round">
      <path d={PATHS[props.name] ?? ''} />
    </svg>
  )
}
