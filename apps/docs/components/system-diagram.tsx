'use client';
import { useState, type ReactNode } from 'react';
import kenya from '@/data/kenya-counties.json';

// How an answer becomes a map, from the question down to the host's storage. The site has no
// geo-server behind it, so the map is SVG, drawn from the same county data as the captures
// in docs/design/examples (see scripts/make-kenya-counties.py).

type County = (typeof kenya.counties)[number];

interface Scale {
  title: string;
  labels: string[];
  colors: string[];
  classOf: (c: County) => number;
  text: (c: County) => string;
}

const breaksToClass = (value: number, breaks: number[]) => breaks.filter((b) => value >= b).length;

const density: Scale = {
  title: 'People per km², 2020',
  labels: ['0', '50', '150', '400', '1,000+'],
  colors: ['#e9f1f9', '#c3d8ed', '#85bbdb', '#4393c7', '#1d5c99'],
  classOf: (c) => breaksToClass(c.density, [50, 150, 400, 1000]),
  text: (c) => `${c.name}: ${c.density.toLocaleString('en')} people per km²`,
};

const change: Scale = {
  title: 'Change, 2020 to 2030',
  labels: ['+10%', '+15%', '+25%', '+35%'],
  colors: ['#f8e3ce', '#f3c296', '#dd9058', '#b85f2f'],
  classOf: (c) => breaksToClass(c.change, [15, 25, 35]),
  text: (c) => `${c.name}: +${c.change}%, projected`,
};

const examples = [
  {
    question: 'Where do most people live in Kenya?',
    brief: ['ds_ke_counties', '47 counties: population, and density in people per km²'],
    code: `counties = VectorLayer("counties", "ds_ke_counties",
  "density", "sequential", [0, 50, 150, 400, 1000, 6000])
legend = MapLegend("People per km²", "counties")
root = GeoMap([37.9, 0.3], 5, "light", [counties, legend])`,
    scale: density,
    projected: false,
  },
  {
    question: 'How could that change by 2030?',
    brief: ['proj_ke_population', 'Observed 2020, projected to 2030: low, baseline and high'],
    code: `change = ChangeLayer("change", "proj_ke_population",
  2020, 2030, "baseline", "percent")
years = TimeSlider("proj_ke_population", "period",
  false, "year", 2030)
root = GeoMap([37.9, 0.3], 5, "light", [change, years])`,
    scale: change,
    projected: true,
  },
];

const serverParts = [
  ['Dataset registry', 'Uploads and links, each with an ID'],
  ['Read-only SQL', 'SELECT only, row limit, timeout'],
  ['Tiles', 'Vector and raster, for the map'],
  ['Boundaries', 'Matches place names to codes'],
  ['Projection checks', 'Validates forecasts you computed'],
];

const storage = ['PostGIS', 'GeoParquet', 'PMTiles', 'Cloud-optimised GeoTIFF', 'S3-compatible storage'];

export function SystemDiagram() {
  const [picked, setPicked] = useState(0);
  const example = examples[picked]!;
  return (
    <figure className="not-prose @container">
      <div className="rounded-xl border bg-fd-card p-4 @3xl:p-6">
        <PartHeading title="Your app" note="Your model, your prompts, your users" />
        <div className="mt-4 grid gap-4 @3xl:grid-cols-[minmax(0,1.15fr)_minmax(0,1fr)] @3xl:gap-6">
          <div className="flex min-w-0 flex-col gap-4">
            <div role="group" aria-label="Pick a question" className="flex flex-col gap-2">
              <span className="text-sm text-fd-muted-foreground">Someone asks</span>
              {examples.map((e, i) => (
                <button
                  key={e.question}
                  type="button"
                  aria-pressed={i === picked}
                  onClick={() => setPicked(i)}
                  className="w-fit cursor-pointer rounded-2xl rounded-bl-sm border px-4 py-2 text-left text-sm font-medium transition-colors hover:border-[#00804c] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#00804c] aria-pressed:border-[#dbe64c] aria-pressed:bg-[#dbe64c] aria-pressed:text-[#001f3f]"
                >
                  {e.question}
                </button>
              ))}
            </div>
            <div className="flex flex-col gap-2">
              <span className="text-sm text-fd-muted-foreground">geo-server tells your model what data there is</span>
              <p className="rounded-lg border bg-fd-background px-4 py-3 text-sm">
                <code className="font-medium">{example.brief[0]}</code>
                <span className="mt-0.5 block text-fd-muted-foreground">{example.brief[1]}</span>
              </p>
            </div>
            <div className="flex min-w-0 flex-1 flex-col gap-2">
              <span className="text-sm text-fd-muted-foreground">Your model names the data and how to show it, never the shapes</span>
              <pre className="min-h-32 flex-1 overflow-x-auto rounded-lg border bg-fd-background p-4 text-[13px] leading-6" tabIndex={0}>
                <code>{example.code}</code>
              </pre>
            </div>
          </div>
          <div className="flex min-w-0 flex-col gap-2">
            <span className="text-sm text-fd-muted-foreground">The components draw the map</span>
            <CountyMap scale={example.scale} projected={example.projected} />
          </div>
        </div>
      </div>

      <Links labels={["Dataset briefs, prompt text and tools, for the model", "Tiles and rows, for the map"]} />

      <div className="rounded-xl bg-[#001f3f] p-4 text-white @3xl:p-6 dark:bg-[#0a2c50]">
        <PartHeading title="geo-server" note="One Docker image, one URL" onDark />
        <ul className="mt-4 grid gap-x-6 gap-y-4 @md:grid-cols-2 @3xl:grid-cols-5">
          {serverParts.map(([name, text]) => (
            <li key={name} className="border-t-2 border-[#dbe64c] pt-2">
              <span className="block text-sm font-medium">{name}</span>
              <span className="mt-0.5 block text-sm text-[#b9c9da]">{text}</span>
            </li>
          ))}
        </ul>
      </div>

      <Links labels={["Files and tables, read in place or uploaded"]} />

      <div className="rounded-xl border bg-fd-card p-4 @3xl:p-6">
        <PartHeading title="Your data" note="In your own database and bucket" />
        <ul className="mt-3 flex flex-wrap gap-2 text-sm">
          {storage.map((s) => (
            <li key={s} className="rounded-md border bg-fd-background px-3 py-1">
              {s}
            </li>
          ))}
        </ul>
      </div>
      <figcaption className="mt-3 text-sm text-fd-muted-foreground">
        Density from WorldPop 2020 counts (CC BY 4.0) and geoBoundaries counties. The 2030 growth rates are made up to show how
        projected values look.
      </figcaption>
    </figure>
  );
}

function PartHeading({ title, note, onDark }: { title: string; note: string; onDark?: boolean }) {
  return (
    <div className="flex flex-wrap items-baseline gap-x-3">
      <span className="text-lg font-semibold">{title}</span>
      <span className={onDark ? 'text-sm text-[#b9c9da]' : 'text-sm text-fd-muted-foreground'}>{note}</span>
    </div>
  );
}

function Links({ labels }: { labels: string[] }) {
  return (
    <div className="flex flex-wrap justify-around gap-x-6 px-4">
      {labels.map((label) => (
        <VerticalArrow key={label}>{label}</VerticalArrow>
      ))}
    </div>
  );
}

/** Everything flows up the page: from storage, through geo-server, to the app. */
function VerticalArrow({ children }: { children: ReactNode }) {
  return (
    <span className="flex items-center gap-2 text-sm text-fd-muted-foreground">
      <svg width="12" height="44" viewBox="0 0 12 44" fill="none" stroke="#00804c" strokeWidth="2" aria-hidden="true" className="shrink-0 dark:stroke-[#dbe64c]">
        <path d="M6 44V2M1.5 7 6 2l4.5 5" />
      </svg>
      {children}
    </span>
  );
}

function CountyMap({ scale, projected }: { scale: Scale; projected: boolean }) {
  return (
    <div className="relative flex-1 overflow-hidden rounded-lg border bg-[#f3f4f0] p-4 text-[#14243a]">
      <svg
        viewBox={`-3 -3 ${kenya.width + 6} ${kenya.height + 6}`}
        role="img"
        aria-label={`Map of Kenya's 47 counties. ${scale.title}${projected ? ', projected' : ''}.`}
        className="mx-auto h-80 w-full"
      >
        {kenya.counties.map((c) => (
          <path
            key={c.name}
            d={c.d}
            fill={scale.colors[scale.classOf(c)]}
            stroke={projected ? '#3b4350' : '#fff'}
            strokeWidth={projected ? 1 : 0.9}
            strokeDasharray={projected ? '4 2.5' : undefined}
            strokeLinejoin="round"
            className="transition-[fill] duration-500 hover:brightness-90 motion-reduce:transition-none"
          >
            <title>{scale.text(c)}</title>
          </path>
        ))}
      </svg>
      {projected && (
        <span className="absolute top-3 right-3 rounded-full border border-dashed border-[#14243a] bg-white px-2.5 py-0.5 text-xs font-semibold">
          Projected
        </span>
      )}
      <div className="mt-3 w-full max-w-64 rounded-md border border-[#dfe3e8] bg-white p-3 text-xs">
        <span className="font-semibold">{scale.title}</span>
        <div className="mt-2 grid" style={{ gridTemplateColumns: `repeat(${scale.colors.length}, 1fr)` }}>
          {scale.colors.map((color, i) => (
            <span key={color}>
              <span className="block h-2.5" style={{ background: color }} />
              <span className="mt-1 block tabular-nums">{scale.labels[i]}</span>
            </span>
          ))}
        </div>
      </div>
    </div>
  );
}
