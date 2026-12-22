// The LevDex mark (three bars on the spring-green tile) with the dot turned into a map pin.
export function Logo({ size = 28 }: { size?: number }) {
  return (
    <svg viewBox="0 0 48 48" width={size} height={size} aria-hidden="true">
      <rect width="48" height="48" rx="11" fill="#dbe64c" />
      <g transform="translate(9.6 9.6) scale(0.6)">
        <rect x="6" y="21" width="9" height="21" rx="4.5" fill="#001f3f" />
        <rect x="19.5" y="6" width="9" height="36" rx="4.5" fill="#001f3f" />
        <rect x="33" y="25" width="9" height="17" rx="4.5" fill="#001f3f" />
        <path d="M37.5 22C37.5 22 30.5 16.5 30.5 11.5a7 7 0 0 1 14 0C44.5 16.5 37.5 22 37.5 22Z" fill="#00804c" />
        <circle cx="37.5" cy="11.5" r="2.4" fill="#fff" />
      </g>
    </svg>
  );
}
