// Logica's own icons: one 20 × 20 line drawing each, drawn in the text colour. Kept as paths here
// so the window needs no icon package.
const PATHS = {
  device: 'M3 6h14v8H3zM6 14v3M14 14v3M6 9h2M10 9h2',
  channels: 'M2 6h4V3h4v3h4V3h4M2 14h3v-3h5v3h3v-3h5',
  decoders: 'M3 5h14M3 10h9M3 15h12',
  search: 'M9 3a6 6 0 1 0 0 12a6 6 0 0 0 0-12zM14 14l4 4',
  analysis: 'M3 17V9M8 17V4M13 17v-6M18 17V7',
  measure: 'M3 3v14M17 3v14M6 10h8M8 8l-2 2l2 2M12 8l2 2l-2 2',
  activity: 'M2 10h4l2-6l4 12l2-6h4',
  settings:
    'M9 2.1L11 2.1L11.4 4.2L13.1 4.9L14.9 3.7L16.3 5.1L15.1 6.9L15.8 8.6L17.9 9L17.9 11L15.8 11.4L15.1 13.1L16.3 14.9L14.9 16.3L13.1 15.1L11.4 15.8L11 17.9L9 17.9L8.6 15.8L6.9 15.1L5.1 16.3L3.7 14.9L4.9 13.1L4.2 11.4L2.1 11L2.1 9L4.2 8.6L4.9 6.9L3.7 5.1L5.1 3.7L6.9 4.9L8.6 4.2zM10 7.4a2.6 2.6 0 1 0 0 5.2a2.6 2.6 0 0 0 0-5.2z',
  play: 'M6 4l10 6l-10 6z',
  file: 'M5 2h7l4 4v12H5zM12 2v4h4',
  plus: 'M10 4v12M4 10h12',
  x: 'M5 5l10 10M15 5L5 15',
  agent: 'M10 2l2.2 5.8L18 10l-5.8 2.2L10 18l-2.2-5.8L2 10l5.8-2.2z',
  person: 'M10 3a3 3 0 1 0 0 6a3 3 0 0 0 0-6zM4 17c0-3 3-5 6-5s6 2 6 5',
  chevronDown: 'M6 8l4 4l4-4',
  chevronUp: 'M6 12l4-4l4 4',
  zoomIn: 'M9 3a6 6 0 1 0 0 12a6 6 0 0 0 0-12zM14 14l4 4M9 6v6M6 9h6',
  zoomOut: 'M9 3a6 6 0 1 0 0 12a6 6 0 0 0 0-12zM14 14l4 4M6 9h6',
  fit: 'M3 7V3h4M17 7V3h-4M3 13v4h4M17 13v4h-4',
  marker: 'M5 18V3h10l-3 4l3 4H5',
  warn: 'M10 3l8 14H2zM10 8v4M10 14.5v.5',
  ok: 'M4 10l4 4l8-9',
  save: 'M4 3h10l3 3v11H4zM7 3v5h6V3M7 17v-5h6v5',
  eye: 'M2 10s3-5 8-5s8 5 8 5s-3 5-8 5s-8-5-8-5zM10 8a2 2 0 1 0 0 4a2 2 0 0 0 0-4z',
  stop: 'M5 5h10v10H5z',
  export: 'M10 13V3M6 7l4-4l4 4M4 13v4h12v-4',
  usb: 'M10 2v13M10 15a2 2 0 1 0 0 3a2 2 0 0 0 0-3zM7 5l3-3l3 3M5 8v3l5 2M15 7v3l-5 2',
  undo: 'M4 8h8a4 4 0 0 1 0 8H8M4 8l3-3M4 8l3 3',
  redo: 'M16 8H8a4 4 0 0 0 0 8h4M16 8l-3-3M16 8l-3 3',
} as const;

export type IconName = keyof typeof PATHS;

/** A decorative icon; the control it sits in carries the name. */
export function Icon({ name, size = 16 }: { name: IconName; size?: number }) {
  return (
    <svg className="lg-icon" viewBox="0 0 20 20" width={size} height={size} aria-hidden="true" focusable="false">
      <path d={PATHS[name]} />
    </svg>
  );
}

/** The Logica mark: a waveform that forms an L (assets/logo). */
export function Mark({ size = 20 }: { size?: number }) {
  return (
    <svg className="lg-mark" viewBox="0 0 64 64" width={size} height={size} aria-hidden="true" focusable="false">
      <path d="M14 10v40h14v-18h13v18h9" fill="none" stroke="currentColor" strokeWidth="7" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}
