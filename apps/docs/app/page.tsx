import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { HomeLayout } from 'fumadocs-ui/layouts/home';
import Link from 'next/link';
import type { ReactNode } from 'react';
import { Goals } from '@/components/goals';
import { SystemDiagram } from '@/components/system-diagram';
import { baseOptions } from '@/lib/layout.shared';
import { basePath } from '@/lib/shared';

// The npm package and the Docker image are released together under one version.
const { version } = JSON.parse(
  readFileSync(join(process.cwd(), '../../packages/openui-geo/package.json'), 'utf8'),
) as { version: string };

const renders = [
  ['RasterLayer', 'Raster grid', 'Population per square kilometre'],
  ['HexLayer', 'Hexagons', 'Points summed into cells'],
  ['PointLayer', 'Points', 'Towns sized by population'],
  ['ScenarioCompare', 'Scenario comparison', 'Low and high growth, with a divider to drag'],
  ['UncertaintyLayer', 'Uncertainty', 'Hatching where the range is wide'],
  ['TimeSlider', 'Time slider', 'Observed and projected years'],
] as const;

export default function Home() {
  return (
    <HomeLayout
      {...baseOptions()}
      links={[
        { text: 'Getting started', url: '/docs/integration/' },
        { text: 'Components', url: '/docs/components/' },
        { text: 'API', url: '/docs/api/' },
        { text: 'Agents', url: '/docs/use-with-agents/' },
      ]}
    >
      <div className="mx-auto flex w-full max-w-6xl flex-col gap-20 px-4 py-14 sm:px-6 md:py-20">
        <section>
          <h1 className="max-w-3xl text-4xl font-semibold tracking-tight text-balance md:text-5xl">
            Let your model answer with a map
          </h1>
          <p className="mt-5 max-w-2xl text-lg text-fd-muted-foreground">
            openui-geo adds map components to OpenUI and one server behind them. Your model picks a dataset and writes a
            few lines. The components fetch the tiles and draw the map.
          </p>
          <div className="mt-7 flex flex-wrap gap-3">
            <Link
              href="/docs/integration/"
              className="rounded-md bg-[#001f3f] px-5 py-2.5 font-medium text-white hover:bg-[#0a3a6b] dark:bg-[#dbe64c] dark:text-[#001f3f] dark:hover:bg-[#e6ef7a]"
            >
              Get started
            </Link>
            <Link href="/docs/components/" className="rounded-md border px-5 py-2.5 font-medium hover:bg-fd-accent">
              Browse the components
            </Link>
          </div>
          <div className="mt-12">
            <SystemDiagram />
          </div>
        </section>

        <Section title="Start with your goal">
          <Goals />
        </Section>

        <Section title="Two things to install" intro="They share a version number, so matching numbers always work together.">
          <div className="grid gap-6 md:grid-cols-2">
            <Install title="The components, in your app" command={`pnpm add @levdex/openui-geo@${version}`} />
            <Install title="The server, next to your data" command={`docker pull ghcr.io/predicta-markets/geo-server:${version}`} />
          </div>
        </Section>

        <Section
          title="What the model can draw"
          intro="Real renders of the components, on Kenya and its neighbours. The basemap is left out so the data is easy to read, and projected values are illustrative."
        >
          <ul className="grid gap-x-6 gap-y-8 sm:grid-cols-2">
            {renders.map(([name, title, text]) => (
              <li key={name}>
                <Link href={`/docs/components/#${name.toLowerCase()}`} className="group block">
                  {/* eslint-disable-next-line @next/next/no-img-element */}
                  <img
                    src={`${basePath}/design/examples/component-${name}.png`}
                    alt=""
                    loading="lazy"
                    className="aspect-[15/7] w-full rounded-lg border object-cover object-top"
                  />
                  <span className="mt-3 block font-medium underline-offset-4 group-hover:underline">{title}</span>
                  <span className="block text-sm text-fd-muted-foreground">{text}</span>
                </Link>
              </li>
            ))}
          </ul>
        </Section>

        <Section
          title="In use at LevDex"
          intro="LevDex is the first app built on openui-geo. Asked for the area of each Kenyan province, its model composed the map, and the app added the totals and the bar chart."
        >
          {/* eslint-disable-next-line @next/next/no-img-element */}
          <img
            src={`${basePath}/design/examples/levdex-kenya-provinces-dashboard.png`}
            alt="A LevDex dashboard: total area, a bar chart of area by province, and a map of Kenya's eight provinces with a legend"
            loading="lazy"
            className="w-full rounded-lg border"
          />
        </Section>
      </div>
    </HomeLayout>
  );
}

function Section({ title, intro, children }: { title: string; intro?: string; children: ReactNode }) {
  return (
    <section>
      <h2 className="text-2xl font-semibold tracking-tight">{title}</h2>
      {intro && <p className="mt-2 max-w-2xl text-fd-muted-foreground">{intro}</p>}
      <div className="mt-6">{children}</div>
    </section>
  );
}

function Install({ title, command }: { title: string; command: string }) {
  return (
    <div className="min-w-0">
      <h3 className="mb-2 font-medium">{title}</h3>
      <pre className="overflow-x-auto rounded-lg border bg-fd-card p-4 text-sm" tabIndex={0}>
        <code>{command}</code>
      </pre>
    </div>
  );
}
