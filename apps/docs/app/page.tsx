import Link from 'next/link';
import { Logo } from '@/components/logo';
import { appDescription, appName } from '@/lib/shared';

export default function Home() {
  return (
    <main className="mx-auto flex w-full max-w-5xl flex-1 flex-col gap-12 px-6 py-16">
      <section className="flex max-w-2xl flex-col gap-6">
        <Logo size={56} />
        <h1 className="text-4xl font-semibold tracking-tight">{appName}</h1>
        <p className="text-lg text-fd-muted-foreground">{appDescription}</p>
        <div className="flex flex-wrap gap-3">
          <Link href="/docs/integration/" className="rounded-md bg-fd-primary px-4 py-2 text-fd-primary-foreground">
            Get started
          </Link>
          <Link href="/docs/" className="rounded-md border px-4 py-2">
            Read the docs
          </Link>
        </div>
      </section>

      <section className="grid gap-4 md:grid-cols-3">
        {[
          ['/docs/use-with-openui/', 'Use with OpenUI', 'Add the geo components to your OpenUI library and render the model\'s answer.'],
          ['/docs/use-in-your-app/', 'Use in your app', 'Render the map components as plain React, with no model involved.'],
          ['/docs/use-with-agents/', 'Use with agents', 'Give Claude, an OpenAI-compatible model or an MCP client the geo tools.'],
        ].map(([href, title, text]) => (
          <Link key={href} href={href!} className="rounded-lg border bg-fd-card p-4 transition-colors hover:bg-fd-accent">
            <span className="block font-medium">{title}</span>
            <span className="mt-1 block text-sm text-fd-muted-foreground">{text}</span>
          </Link>
        ))}
      </section>

      <section className="flex flex-col gap-4">
        <div className="max-w-2xl">
          <h2 className="text-2xl font-semibold">What a host's model composes</h2>
          <p className="mt-1 text-fd-muted-foreground">
            The model names a dataset and a measure. It never writes coordinates. These maps are drawn from real
            data by the same components your app gets.
          </p>
        </div>
        <figure className="overflow-hidden rounded-lg border bg-fd-card">
          {/* eslint-disable-next-line @next/next/no-img-element */}
          <img src="/design/examples/levdex-kenya-provinces-dashboard.png" alt="A LevDex dashboard with a Kenya county choropleth, legend and chart" className="w-full" />
          <figcaption className="p-3 text-sm text-fd-muted-foreground">Kenya counties in LevDex, the first host app.</figcaption>
        </figure>
        <div className="grid gap-6 md:grid-cols-2">
          {[
            ['population-density-kenya-counties.png', 'Population density, Kenya counties', 'A vector layer in five classes. WorldPop 2020 and geoBoundaries.'],
            ['population-grid-kenya.png', 'Population grid, Kenya', 'A raster layer at one square kilometre. WorldPop 2020.'],
            ['component-ChangeLayer.png', 'Projected change, 2026 against 2020', 'Dashed outlines and a Projected tag. The growth rates are illustrative.'],
            ['component-HexLayer.png', 'Places summed per hexagon', 'Natural Earth populated places over county density.'],
          ].map(([file, title, text]) => (
            <figure key={file} className="overflow-hidden rounded-lg border bg-fd-card">
              {/* eslint-disable-next-line @next/next/no-img-element */}
              <img src={`/design/examples/${file}`} alt={title} className="w-full" />
              <figcaption className="p-3 text-sm">
                <span className="block font-medium">{title}</span>
                <span className="text-fd-muted-foreground">{text}</span>
              </figcaption>
            </figure>
          ))}
        </div>
        <p className="text-sm text-fd-muted-foreground">
          See every component on the <Link className="underline" href="/docs/components/">components page</Link>, and how a
          projection file becomes a map in the <Link className="underline" href="/docs/projection-contract/">projection contract</Link>.
        </p>
      </section>
    </main>
  );
}
