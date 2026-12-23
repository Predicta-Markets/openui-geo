'use client';
import { useState, type ReactNode } from 'react';
import kenya from '@/data/kenya-counties.json';

// How an answer becomes a map, from the question down to the host's storage, drawn as a map sheet.
// The site has no geo-server behind it, so the layers are SVG, drawn from the same data as the
// captures in docs/design/examples (see scripts/make-kenya-counties.py).
//
// There are two sheets, wide and tall, built from the same parts. A container query picks one, so
// the text stays readable on a phone and in the narrower docs column.

// Set per theme in app/global.css.
const ground = 'var(--sch-ground)';
const region = 'var(--sch-region)';
const panel = 'var(--sch-panel)';
const line = 'var(--sch-line)';
const ink = 'var(--sch-ink)';
const soft = 'var(--sch-soft)';
const accent = 'var(--sch-accent)';
const plateLine = 'var(--sch-plate-line)';
const mono = 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace';

type County = (typeof kenya.counties)[number];

const classOf = (value: number, breaks: number[]) => breaks.filter((b) => value >= b).length;
const blues = ['#e9f1f9', '#c3d8ed', '#85bbdb', '#4393c7', '#1d5c99'];
const oranges = ['#f8e3ce', '#f3c296', '#dd9058', '#b85f2f'];
const viridis = ['#440154', '#3b528b', '#21918c', '#5ec962', '#fde725'];

interface Example {
  question: string;
  dataset: string;
  about: string[];
  code: string[];
  layers: { name: string; note: string; plate: ReactNode }[];
}

const examples: Example[] = [
  {
    question: 'Where do people live in Kenya?',
    dataset: 'ds_ke_counties',
    about: ['47 counties, 2020', 'population', 'density, people per km²'],
    code: [
      'grid = RasterLayer("grid",',
      '  "ds_ke_grid", "viridis", [0, 300])',
      'counties = VectorLayer("counties",',
      '  "ds_ke_counties", "density",',
      '  "sequential", [0, 50, 150,',
      '  400, 1000, 6000])',
      'towns = PointLayer("towns",',
      '  "ds_ke_towns", null, "population")',
      'root = GeoMap([37.9, 0.3], 5,',
      '  "light", [grid, counties, towns])',
    ],
    layers: [
      { name: 'PointLayer', note: 'towns', plate: <Towns /> },
      { name: 'VectorLayer', note: 'people per km²', plate: <Counties /> },
      { name: 'RasterLayer', note: 'population grid', plate: <Grid /> },
    ],
  },
  {
    question: 'How could that change by 2030?',
    dataset: 'proj_ke_population',
    about: ['Observed 2020', 'Projected to 2030', 'low, baseline and high'],
    code: [
      'grid = RasterLayer("grid",',
      '  "ds_ke_grid", "viridis", [0, 300])',
      'change = ChangeLayer("change",',
      '  "proj_ke_population",',
      '  2020, 2030, "baseline", "percent")',
      'years = TimeSlider(',
      '  "proj_ke_population", "period")',
      'root = GeoMap([37.9, 0.3], 5,',
      '  "light", [grid, change, years])',
    ],
    layers: [
      { name: 'TimeSlider', note: '2020 to 2030', plate: <Years /> },
      { name: 'ChangeLayer', note: 'projected', plate: <Counties projected /> },
      { name: 'RasterLayer', note: 'population grid', plate: <Grid /> },
    ],
  },
];

export function SystemDiagram() {
  const [picked, setPicked] = useState(0);
  const props = { example: examples[picked]!, picked, onPick: setPicked };
  return (
    <figure className="not-prose @container">
      <WideSheet {...props} />
      <TallSheet {...props} />
      <figcaption className="mt-3 text-sm text-fd-muted-foreground">
        Pick a question to see its answer. Counties from geoBoundaries, population from WorldPop 2020 (CC BY 4.0), towns from
        Natural Earth. The 2030 growth rates are made up to show how projected values look.
      </figcaption>
    </figure>
  );
}

interface SheetProps {
  example: Example;
  picked: number;
  onPick: (index: number) => void;
}

function WideSheet({ example, picked, onPick }: SheetProps) {
  return (
    <Sheet width={1200} height={908} className="hidden @3xl:block">
      <Region x={40} y={40} width={1120} height={526} title="Your app" />
      <Wire d={picked === 0 ? 'M356 118H396' : 'M356 168H396'} />
      <Wire d="M620 184V222" />
      <Wire d="M724 506H754V330H768" />
      <Wire d="M200 628V434" />
      <Wire d="M396 506H362V208H480V184" />
      <Wire d="M344 320H362" />
      <Wire d="M950 628V482" />
      <Wire d="M600 800V752" />
      <Label x={352} y={490} end>What it can draw</Label>
      <Label x={214} y={600}>What data there is</Label>
      <Label x={964} y={600}>Tiles and rows</Label>
      <Label x={614} y={781}>Read in place, or uploaded</Label>

      <Questions x={64} y={98} width={292} picked={picked} onPick={onPick} />
      <Brief x={64} y={278} width={280} example={example} />
      <Model x={396} y={88} width={328} />
      <OpenUI x={380} y={222} width={360} lines={example.code} />
      <Stack x={768} y={86} layers={example.layers} />
      <Server x={40} y={628} width={1120} height={124} columns={5} />
      <Storage x={40} y={800} width={1120} height={68} columns={5} />
    </Sheet>
  );
}

function TallSheet({ example, picked, onPick }: SheetProps) {
  return (
    <Sheet width={400} height={1948} className="@3xl:hidden">
      <Region x={20} y={20} width={360} height={1352} title="Your app" />
      <Wire d="M200 174V214" />
      <Wire d="M200 370V410" />
      <Wire d="M60 556V506" />
      <Wire d="M300 506V556" />
      <Wire d="M282 868V920" />
      <Wire d="M100 1428V1372" />
      <Wire d="M100 1760V1704" />
      <Label x={74} y={536}>What it can draw</Label>
      <Label x={114} y={1405}>Briefs, tiles and rows</Label>
      <Label x={114} y={1737}>Read in place, or uploaded</Label>

      <Questions x={36} y={74} width={328} picked={picked} onPick={onPick} />
      <Brief x={36} y={214} width={328} example={example} />
      <Model x={36} y={410} width={328} />
      <OpenUI x={28} y={556} width={344} lines={example.code} />
      <Stack x={16} y={938} scale={0.94} gap={112} layers={example.layers} />
      <Server x={20} y={1428} width={360} height={276} columns={2} />
      <Storage x={20} y={1760} width={360} height={164} columns={2} />
    </Sheet>
  );
}

/** The sheet: a quiet ground, a faint graticule and the ruled border of a printed map. */
function Sheet({ width, height, className, children }: { width: number; height: number; className: string; children: ReactNode }) {
  const grid = [];
  for (let x = 80; x < width; x += 80) grid.push(`M${x} 8V${height - 8}`);
  for (let y = 80; y < height; y += 80) grid.push(`M8 ${y}H${width - 8}`);
  return (
    <svg viewBox={`0 0 ${width} ${height}`} className={`schematic w-full rounded-lg ${className}`} fontFamily="inherit">
      <rect width={width} height={height} fill={ground} />
      <path d={grid.join('')} stroke="var(--sch-grid)" />
      <rect x="6" y="6" width={width - 12} height={height - 12} fill="none" stroke={line} strokeWidth="5" />
      <rect x="6" y="6" width={width - 12} height={height - 12} fill="none" stroke="var(--sch-frame)" strokeWidth="3" strokeDasharray="40 40" />
      {children}
    </svg>
  );
}

function Region({ x, y, width, height, title }: { x: number; y: number; width: number; height: number; title: string }) {
  return (
    <g>
      <rect x={x} y={y} width={width} height={height} rx="10" fill={region} stroke={line} />
      <text x={x + 24} y={y + 34} fill={ink} fontSize="19" fontWeight="600">
        {title}
      </text>
    </g>
  );
}

function Wire({ d }: { d: string }) {
  return (
    <g fill="none" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={d} stroke="var(--sch-wire)" strokeWidth="2" />
      <path d={d} stroke={accent} strokeWidth="5" strokeDasharray="0 28" className="wire-flow" />
    </g>
  );
}

function Label({ x, y, end, children }: { x: number; y: number; end?: boolean; children: ReactNode }) {
  return (
    <text x={x} y={y} fill={soft} fontSize="14" textAnchor={end ? 'end' : undefined}>
      {children}
    </text>
  );
}

function Questions({ x, y, width, picked, onPick }: { x: number; y: number; width: number; picked: number; onPick: (i: number) => void }) {
  return (
    <foreignObject x={x - 4} y={y - 4} width={width + 8} height={108}>
      <div role="group" aria-label="Pick a question" className="flex flex-col gap-2.5 p-1">
        {examples.map((e, i) => (
          <button
            key={e.question}
            type="button"
            aria-pressed={i === picked}
            onClick={() => onPick(i)}
            className="h-10 w-full cursor-pointer rounded-2xl rounded-bl-sm border border-[var(--sch-line)] bg-[var(--sch-panel)] px-4 text-left text-[15px] font-medium text-[var(--sch-ink)] transition-colors hover:border-[var(--sch-accent)] focus-visible:outline-2 focus-visible:outline-[var(--sch-accent)] aria-pressed:border-[#dbe64c] aria-pressed:bg-[#dbe64c] aria-pressed:text-[#001f3f]"
          >
            {e.question}
          </button>
        ))}
      </div>
    </foreignObject>
  );
}

function Brief({ x, y, width, example }: { x: number; y: number; width: number; example: Example }) {
  return (
    <g>
      <rect x={x} y={y} width={width} height="156" rx="8" fill={panel} stroke={line} />
      <path d={`M${x} ${y + 44}H${x + width}`} stroke={line} />
      <text x={x + 18} y={y + 28} fill={accent} fontSize="15" fontFamily={mono}>
        {example.dataset}
      </text>
      {example.about.map((text, i) => (
        <g key={text}>
          <rect x={x + 18} y={y + 62 + i * 29} width="8" height="8" rx="2" fill={plateLine} />
          <text x={x + 38} y={y + 71 + i * 29} fill={ink} fontSize="15">
            {text}
          </text>
        </g>
      ))}
    </g>
  );
}

function Model({ x, y, width }: { x: number; y: number; width: number }) {
  // Nodes and links: the usual sign for a neural network.
  const left = [22, 48, 74];
  const right = [35, 61];
  return (
    <g>
      <rect x={x} y={y} width={width} height="96" rx="8" fill={panel} stroke={line} />
      <g transform={`translate(${x + 26} ${y})`} stroke={accent} strokeWidth="1.5" fill={accent} aria-hidden="true">
        {left.flatMap((a) => right.map((b) => <path key={`${a}-${b}`} d={`M0 ${a}L30 ${b}`} />))}
        {right.map((b) => <path key={b} d={`M30 ${b}L56 48`} />)}
        {left.map((a) => <circle key={a} cx="0" cy={a} r="5" />)}
        {right.map((b) => <circle key={b} cx="30" cy={b} r="5" />)}
        <circle cx="56" cy="48" r="6" />
      </g>
      <text x={x + 106} y={y + 42} fill={ink} fontSize="19" fontWeight="600">
        Your model
      </text>
      <text x={x + 106} y={y + 65} fill={soft} fontSize="14">
        Claude, or OpenAI-compatible
      </text>
    </g>
  );
}

/**
 * What OpenUI does: its library sets what the model can draw, the model answers in OpenUI Lang, and its
 * renderer turns that answer into React. This package adds the geo components to the library.
 */
function OpenUI({ x, y, width, lines }: { x: number; y: number; width: number; lines: string[] }) {
  const inset = (width - 328) / 2;
  const parts = [
    { name: 'Library', text: 'With geoComponents' },
    { name: 'Renderer', text: 'Draws the answer' },
  ];
  return (
    <g>
      <rect x={x} y={y} width={width} height="326" rx="10" fill={ground} stroke={accent} strokeWidth="2" />
      <text x={x + inset + 4} y={y + 27} fill={ink} fontSize="19" fontWeight="600">
        OpenUI
        <tspan dx="12" fill={soft} fontSize="14" fontWeight="400">
          The answer is OpenUI Lang
        </tspan>
      </text>
      <Code x={x + inset} y={y + 40} width={328} lines={lines} />
      <Wire d={`M${x + inset + 246} ${y + 242}V${y + 256}`} />
      {parts.map((part, i) => (
        <g key={part.name} transform={`translate(${x + inset + i * 168} ${y + 256})`}>
          <rect width="160" height="56" rx="8" fill={panel} stroke={line} />
          <text x="14" y="24" fill={ink} fontSize="15" fontWeight="600">
            {part.name}
          </text>
          <text x="14" y="43" fill={soft} fontSize="13">
            {part.text}
          </text>
        </g>
      ))}
    </g>
  );
}

function Code({ x, y, width, lines }: { x: number; y: number; width: number; lines: string[] }) {
  return (
    <g>
      <rect x={x} y={y} width={width} height="202" rx="8" fill={panel} stroke={line} />
      <g fontFamily={mono} fontSize="14" fill={ink}>
        {lines.map((text, i) => (
          <text key={text} x={x + 16} y={y + (202 - (lines.length - 1) * 19) / 2 + 5 + i * 19} xmlSpace="preserve">
            <CodeLine text={text} />
          </text>
        ))}
      </g>
    </g>
  );
}

/** Component names stand out, because each one is a layer in the stack beside it. */
function CodeLine({ text }: { text: string }) {
  const match = text.match(/^(\w+ = )(\w+)(.*)$/);
  if (!match) return text;
  return (
    <>
      {match[1]}
      <tspan fill={accent} fontWeight="700">
        {match[2]}
      </tspan>
      {match[3]}
    </>
  );
}

// The plates of the stack are lying sheets: this matrix tilts a north-up map.
const tilt = 'matrix(.53 .12 -.27 .24 0 0)';
const plate = { x: -20, y: -16, w: 440, h: 540 };
const corner = (px: number, py: number) => [0.53 * px - 0.27 * py, 0.12 * px + 0.24 * py] as const;

function Stack({ x, y, scale = 1, gap = 112, layers }: { x: number; y: number; scale?: number; gap?: number; layers: Example['layers'] }) {
  const [leftX, leftY] = corner(plate.x, plate.y + plate.h);
  const [rightX, rightY] = corner(plate.x + plate.w, plate.y);
  const [frontX, frontY] = corner(plate.x + plate.w, plate.y + plate.h);
  const drop = gap * (layers.length - 1);
  return (
    <g transform={`translate(${x} ${y}) scale(${scale}) translate(${-leftX} 8)`}>
      <g stroke={line} aria-hidden="true">
        <path d={`M${leftX} ${leftY}v${drop}M${rightX} ${rightY}v${drop}`} />
      </g>
      {[...layers.keys()].reverse().map((i) => (
        <g key={`${layers[i]!.name}-${layers[i]!.note}`} transform={`translate(0 ${i * gap})`}>
          <g transform={tilt}>
            <rect
              x={plate.x}
              y={plate.y}
              width={plate.w}
              height={plate.h}
              rx="14"
              fill="var(--sch-plate)"
              fillOpacity={i === layers.length - 1 ? 1 : 0.7}
              stroke={plateLine}
              strokeWidth="2"
            />
            {layers[i]!.plate}
          </g>
        </g>
      ))}
      <path d={`M${frontX} ${frontY}v${drop}`} stroke={line} aria-hidden="true" />
      {layers.map((layer, i) => (
        <g key={layer.name} transform={`translate(${frontX - 6} ${frontY + i * gap - 18})`}>
          <rect width="136" height="46" rx="6" fill={panel} stroke={plateLine} />
          <text x="12" y="19" fill={ink} fontSize="15" fontWeight="600">
            {layer.name}
          </text>
          <text x="12" y="37" fill={soft} fontSize="14">
            {layer.note}
          </text>
        </g>
      ))}
    </g>
  );
}

function Counties({ projected }: { projected?: boolean }) {
  const fill = (c: County) =>
    projected ? oranges[classOf(c.change, [15, 25, 35])] : blues[classOf(c.density, [50, 150, 400, 1000])];
  return (
    <g stroke={projected ? '#3b2a1c' : 'var(--sch-border)'} strokeWidth={projected ? 1.8 : 1} strokeDasharray={projected ? '6 4' : undefined} strokeLinejoin="round">
      {kenya.counties.map((c) => (
        <path key={c.name} d={c.d} fill={fill(c)}>
          <title>{projected ? `${c.name}: +${c.change}%, projected` : `${c.name}: ${c.density.toLocaleString('en')} people per km²`}</title>
        </path>
      ))}
    </g>
  );
}

function Outline() {
  return (
    <g fill={plateLine} fillOpacity=".18" stroke={plateLine}>
      {kenya.counties.map((c) => (
        <path key={c.name} d={c.d} />
      ))}
    </g>
  );
}

function Grid() {
  const [w, h] = kenya.cellSize as [number, number];
  return (
    <g>
      {(kenya.cells as [number, number, number][]).map(([x, y, k]) => (
        <rect key={`${x},${y}`} x={x} y={y} width={w - 1.5} height={h - 1.5} fill={viridis[k]} />
      ))}
    </g>
  );
}

function Towns() {
  return (
    <>
      <Outline />
      <g fill={accent} fillOpacity=".85" stroke={ground} strokeWidth="1.5">
        {kenya.towns.map((t) => (
          <circle key={t.name} cx={t.at[0]} cy={t.at[1]} r={6 + Math.sqrt(t.population) / 62}>
            <title>{`${t.name}: ${t.population.toLocaleString('en')} people`}</title>
          </circle>
        ))}
      </g>
    </>
  );
}

function Years() {
  const years = [2020, 2022, 2024, 2026, 2028, 2030];
  return (
    <>
      <Outline />
      <g transform="translate(10 250)">
        <path d="M0 0H380" stroke={accent} strokeWidth="10" strokeLinecap="round" />
        {years.map((year, i) => (
          <g key={year} transform={`translate(${i * 76} 0)`}>
            <circle r="9" fill={i === 0 ? ink : ground} stroke={ink} strokeWidth="3" strokeDasharray={i === 0 ? undefined : '5 4'} />
            <text y="48" textAnchor="middle" fill={ink} fontSize="27" fontWeight="600">
              {i % 5 === 0 ? year : ''}
            </text>
          </g>
        ))}
        <circle cx="380" r="20" fill={accent} stroke={ground} strokeWidth="4" />
      </g>
    </>
  );
}

interface BoxProps {
  x: number;
  y: number;
  width: number;
  height: number;
  columns: number;
}

const serverParts: { name: string; text: string; icon: ReactNode }[] = [
  { name: 'Dataset registry', text: 'An ID for each file', icon: <path d="M2 4h24v6H2zM2 13h24v6H2zM2 22h24v5H2zM6 7h1M6 16h1M6 24.5h1" /> },
  { name: 'Read-only SQL', text: 'Row limit, timeout', icon: <path d="M2 4h26v23H2zM2 10h26M7 15l4 3.5-4 3.5M14 22h8" /> },
  { name: 'Tiles', text: 'Vector and raster', icon: <path d="M2 3h11v11H2zM17 3h11v11H17zM2 18h11v11H2zM17 18h11v11H17z" /> },
  { name: 'Boundaries', text: 'Names to codes', icon: <path d="M3 9l9-6 15 5-2 12-11 8L4 22zM12 3l3 12 10 5M15 15L4 22" /> },
  { name: 'Projection checks', text: 'For your forecasts', icon: <><path d="M2 3v25h27M6 22l7-6" /><path d="M13 16l6-3 8-9" strokeDasharray="3 3" /></> },
];

function Server({ x, y, width, height, columns }: BoxProps) {
  const inner = (width - 48) / columns;
  return (
    <g>
      <rect x={x} y={y} width={width} height={height} rx="10" fill={panel} stroke={accent} strokeWidth="2" />
      <text x={x + 24} y={y + 34} fill={ink} fontSize="19" fontWeight="600">
        geo-server
        <tspan dx="14" fill={soft} fontSize="14" fontWeight="400">
          One Docker image, one URL
        </tspan>
      </text>
      {serverParts.map((part, i) => {
        const px = x + 24 + (i % columns) * inner;
        const py = y + 60 + Math.floor(i / columns) * 72;
        return (
          <g key={part.name} transform={`translate(${px} ${py})`}>
            <g fill="none" stroke={accent} strokeWidth="1.8" strokeLinejoin="round" strokeLinecap="round" aria-hidden="true">
              {part.icon}
            </g>
            <text x="40" y="13" fill={ink} fontSize={columns === 2 ? 13 : 15} fontWeight="600">
              {part.name}
            </text>
            <text x="40" y="32" fill={soft} fontSize={columns === 2 ? 12 : 14}>
              {part.text}
            </text>
          </g>
        );
      })}
    </g>
  );
}

const stores: { name: string; icon: ReactNode }[] = [
  { name: 'PostGIS', icon: <path d="M2 6c0-5 24-5 24 0v16c0 5-24 5-24 0zM2 6c0 5 24 5 24 0M2 14c0 5 24 5 24 0" /> },
  { name: 'GeoParquet', icon: <path d="M4 2h14l6 6v20H4zM18 2v6h6M8 14h12M8 19h12M8 24h12" /> },
  { name: 'PMTiles', icon: <path d="M10 2h8v7h-8zM5 11h9v7H5zM14 11h9v7h-9zM1 20h9v7H1zM10 20h9v7h-9zM19 20h9v7h-9z" /> },
  { name: 'GeoTIFF', icon: <path d="M2 3h25v25H2zM2 11.300h25M2 19.600h25M10.300 3v25M18.600 3v25" /> },
  { name: 'S3 bucket', icon: <path d="M2 6c0-5 24-5 24 0l-4 20c-1 3-15 3-16 0zM2 6c0 5 24 5 24 0" /> },
];

function Storage({ x, y, width, height, columns }: BoxProps) {
  // On the wide sheet the title takes the first column's width, so the icons share what is left.
  const wide = columns > 2;
  const start = wide ? 170 : 24;
  const inner = (width - start - 24) / columns;
  return (
    <g>
      <rect x={x} y={y} width={width} height={height} rx="10" fill={region} stroke={line} />
      <text x={x + 24} y={y + (wide ? height / 2 + 7 : 34)} fill={ink} fontSize="19" fontWeight="600">
        Your data
      </text>
      {stores.map((store, i) => (
        <g key={store.name} transform={`translate(${x + start + (i % columns) * inner} ${y + (wide ? height / 2 - 15 : 52 + Math.floor(i / columns) * 37)})`}>
          <g transform={wide ? undefined : 'scale(.8)'} fill="none" stroke={soft} strokeWidth="1.8" strokeLinejoin="round" aria-hidden="true">
            {store.icon}
          </g>
          <text x="40" y={wide ? 20 : 17} fill={ink} fontSize="15">
            {store.name}
          </text>
        </g>
      ))}
    </g>
  );
}
