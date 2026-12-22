import Link from 'next/link';
import { SampleMap } from '@/components/sample-map';
import { appDescription, appName } from '@/lib/shared';

export default function Home() {
  return (
    <main className="mx-auto flex w-full max-w-5xl flex-1 flex-col gap-12 px-6 py-16">
      <section className="flex max-w-2xl flex-col gap-6">
        <h1 className="text-4xl font-semibold tracking-tight">{appName}</h1>
        <p className="text-lg text-fd-muted-foreground">{appDescription}</p>
        <div className="flex flex-wrap gap-3">
          <Link href="/docs/integration/" className="rounded-md bg-fd-primary px-4 py-2 text-fd-primary-foreground">
            Integrate in five steps
          </Link>
          <Link href="/docs/" className="rounded-md border px-4 py-2">
            Read the docs
          </Link>
        </div>
      </section>

      <section className="flex flex-col gap-4">
        <div className="max-w-2xl">
          <h2 className="text-2xl font-semibold">What a host's model composes</h2>
          <p className="mt-1 text-fd-muted-foreground">
            The model names a dataset and a measure. It never writes coordinates. These two maps show the kind of
            answer the components draw. The boundaries are real, the values are samples, and projected values
            look different from observed ones.
          </p>
        </div>
        <div className="grid gap-6 md:grid-cols-2">
          <SampleMap mode="observed" title="Registrations by province, 2024" caption="Observed, in thousands" />
          <SampleMap mode="projected" title="Change in registrations, 2024 to 2030" caption="Baseline scenario" />
        </div>
      </section>
    </main>
  );
}
