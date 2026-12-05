// Monochrome line icons (stroke = currentColor).

const paths: Record<string, React.ReactNode> = {
  story: (
    <>
      <path d="M12 6c-1.8-1.3-4.4-2-8-2v14c3.6 0 6.2.7 8 2 1.8-1.3 4.4-2 8-2V4c-3.6 0-6.2.7-8 2z" />
      <path d="M12 6v14" />
    </>
  ),
  characters: (
    <>
      <circle cx="12" cy="8" r="4" />
      <path d="M4 21c0-4 3.6-7 8-7s8 3 8 7" />
    </>
  ),
  variables: <path d="M8 4C6 4 5 5 5 7v2c0 1.5-1 2.5-2 3 1 .5 2 1.5 2 3v2c0 2 1 3 3 3M16 4c2 0 3 1 3 3v2c0 1.5 1 2.5 2 3-1 .5-2 1.5-2 3v2c0 2-1 3-3 3" />,
  functions: <path d="M15.5 4H14a3 3 0 0 0-3 3v10a3 3 0 0 1-3 3H6.5M8 11h7" />,
  tags: <path d="M5 9h15M4 15h15M10.5 3.5l-2 17M15.5 3.5l-2 17" />,
  dialogue: <path d="M5 4.5h14a2 2 0 0 1 2 2v8.5a2 2 0 0 1-2 2h-7.5L7 20.5V17H5a2 2 0 0 1-2-2V6.5a2 2 0 0 1 2-2z" />,
  plus: <path d="M12 5v14M5 12h14" />,
  event: (
    <>
      <rect x="3.5" y="4.5" width="17" height="15" rx="2.5" />
      <path d="M10 9.2v5.6l4.6-2.8z" />
    </>
  ),
  folder: <path d="M3 6.5A1.5 1.5 0 0 1 4.5 5H9l2 2.5h8.5A1.5 1.5 0 0 1 21 9v9.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18.5z" />,
  problems: (
    <>
      <path d="M12 3.5 2.5 20h19z" />
      <path d="M12 10v4.5M12 17.2v.3" />
    </>
  ),
}

export type IconName = keyof typeof paths

/** Leading "+" for "add" buttons: a drawn icon, so it sits centred on the text (a "+" glyph does not). */
export function Plus() {
  return (
    <svg className="plus-icon" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={2.6} strokeLinecap="round" aria-hidden="true">
      <path d="M12 4v16M4 12h16" />
    </svg>
  )
}

/** Small inline line icon used in menus. */
export function MenuIcon({ name }: { name: IconName }) {
  return (
    <span className="menu-icon">
      <Icon name={name} size={15} />
    </span>
  )
}

/** App logo: a speech bubble holding numbered dialogue choices, one selected (same as the window icon). */
export function LogoMark({ size = 22 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="7 9 106 106" aria-hidden="true">
      <path d="M22 22h76a8 8 0 0 1 8 8v50a8 8 0 0 1-8 8H52l-16 14V88H22a8 8 0 0 1-8-8V30a8 8 0 0 1 8-8z" fill="none" stroke="#d6dade" strokeWidth="7" strokeLinejoin="round" />
      <circle cx="34" cy="39" r="5.5" fill="#d6dade" />
      <path d="M46 39h44" stroke="#d6dade" strokeWidth="7" strokeLinecap="round" />
      <circle cx="34" cy="55" r="5.5" fill="#98e28c" />
      <path d="M46 55h44" stroke="#98e28c" strokeWidth="7" strokeLinecap="round" />
      <circle cx="34" cy="71" r="5.5" fill="#d6dade" />
      <path d="M46 71h28" stroke="#d6dade" strokeWidth="7" strokeLinecap="round" />
    </svg>
  )
}

export function Icon({ name, size = 18 }: { name: IconName; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.7} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      {paths[name]}
    </svg>
  )
}
