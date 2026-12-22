import provinces from '@/data/kenya-provinces.json';

// A static, build-time map of real boundaries (Natural Earth, public domain) with made-up values.
// The values are samples: the docs site has no geo-server behind it, so the maps are SVG, not live layers.

type Ring = number[][];
type Feature = {
  properties: { name: string };
  geometry: { coordinates: Ring[][] };
};

const features = (provinces as unknown as { features: Feature[] }).features;

const W = 360;
const H = 400;
const PAD = 8;
const all = features.flatMap((f) => f.geometry.coordinates.flatMap((p) => p[0] ?? []));
const lons = all.map((p) => p[0]!);
const lats = all.map((p) => p[1]!);
const minLon = Math.min(...lons);
const maxLon = Math.max(...lons);
const minLat = Math.min(...lats);
const maxLat = Math.max(...lats);
const kx = Math.cos((((minLat + maxLat) / 2) * Math.PI) / 180);
const scale = Math.min((W - 2 * PAD) / ((maxLon - minLon) * kx), (H - 2 * PAD) / (maxLat - minLat));
const ox = (W - (maxLon - minLon) * kx * scale) / 2;
const oy = (H - (maxLat - minLat) * scale) / 2;
const px = (lon: number, lat: number): [number, number] => [
  ox + (lon - minLon) * kx * scale,
  oy + (maxLat - lat) * scale,
];

function path(f: Feature) {
  return f.geometry.coordinates
    .map((poly) =>
      poly
        .map(
          (ring) =>
            `M${ring.map(([lon, lat]) => px(lon!, lat!).map((n) => n.toFixed(1)).join(',')).join('L')}Z`,
        )
        .join(''),
    )
    .join('');
}

function label(f: Feature): [number, number] {
  const ring = f.geometry.coordinates
    .map((p) => p[0] ?? [])
    .sort((a, b) => b.length - a.length)[0]!;
  const lon = ring.reduce((s, p) => s + p[0]!, 0) / ring.length;
  const lat = ring.reduce((s, p) => s + p[1]!, 0) / ring.length;
  return px(lon, lat);
}

function mix(a: number[], b: number[], t: number) {
  return `rgb(${a.map((v, i) => Math.round(v + (b[i]! - v) * t)).join(',')})`;
}

// Sample values per province (registrations in thousands, and change 2024 to 2030 in percent).
const sample: Record<string, { value: number; change: number }> = {
  Central: { value: 38, change: 12 },
  Coast: { value: 44, change: 31 },
  Eastern: { value: 27, change: 8 },
  Nairobi: { value: 96, change: 41 },
  'North-Eastern': { value: 6, change: -9 },
  Nyanza: { value: 33, change: -4 },
  'Rift Valley': { value: 52, change: 18 },
  Western: { value: 21, change: -14 },
};

const sequential = (v: number) => mix([226, 239, 252], [30, 64, 150], v / 100);
const diverging = (c: number) =>
  c < 0 ? mix([247, 247, 247], [58, 110, 190], Math.min(-c / 20, 1)) : mix([247, 247, 247], [230, 120, 30], Math.min(c / 40, 1));

export function SampleMap({
  title,
  caption,
  mode,
}: {
  title: string;
  caption: string;
  mode: 'observed' | 'projected';
}) {
  const projected = mode === 'projected';
  return (
    <figure className="flex flex-col gap-2 rounded-lg border bg-fd-card p-4">
      <figcaption className="flex items-start justify-between gap-2">
        <span>
          <span className="block font-medium">{title}</span>
          <span className="block text-sm text-fd-muted-foreground">{caption}</span>
        </span>
        <span className="flex shrink-0 gap-1 text-xs">
          {projected && <span className="rounded-full border border-dashed px-2 py-0.5">Projected</span>}
          <span className="rounded-full border px-2 py-0.5 text-fd-muted-foreground">Sample data</span>
        </span>
      </figcaption>
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`${title}, sample map of Kenya's provinces`} className="w-full">
        {features.map((f) => {
          const s = sample[f.properties.name];
          return (
            <path
              key={f.properties.name}
              d={path(f)}
              fill={s ? (projected ? diverging(s.change) : sequential(s.value)) : '#ddd'}
              stroke="#555"
              strokeWidth={projected ? 1.4 : 0.8}
              strokeDasharray={projected ? '5 3' : undefined}
              strokeLinejoin="round"
            />
          );
        })}
        {features.map((f) => {
          // Nairobi is too small to hold its label, so the label sits beside it.
          const nairobi = f.properties.name === 'Nairobi';
          const [lx, ly] = label(f);
          const [x, y] = nairobi ? [lx + 34, ly + 26] : [lx, ly];
          const s = sample[f.properties.name];
          const text = s ? (projected ? `${s.change > 0 ? '+' : ''}${s.change}%` : `${s.value}k`) : '';
          const dark = !nairobi && !projected && (s?.value ?? 0) > 60;
          return (
            <g key={`l-${f.properties.name}`} fontSize="10" textAnchor="middle" fill={dark ? '#fff' : '#222'}>
              <text x={x} y={y - 2}>{f.properties.name}</text>
              <text x={x} y={y + 10} fontWeight="600">{text}</text>
            </g>
          );
        })}
      </svg>
      <div className="flex items-center gap-2 text-xs text-fd-muted-foreground">
        {projected ? (
          <>
            <span>-20%</span>
            <span className="h-2 flex-1 rounded" style={{ background: `linear-gradient(90deg, ${diverging(-20)}, ${diverging(0)}, ${diverging(40)})` }} />
            <span>+40%</span>
          </>
        ) : (
          <>
            <span>0</span>
            <span className="h-2 flex-1 rounded" style={{ background: `linear-gradient(90deg, ${sequential(0)}, ${sequential(100)})` }} />
            <span>100k</span>
          </>
        )}
      </div>
    </figure>
  );
}
