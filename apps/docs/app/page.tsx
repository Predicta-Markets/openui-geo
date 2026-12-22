import Link from 'next/link';
import { appDescription, appName } from '@/lib/shared';

export default function Home() {
  return (
    <main className="mx-auto flex w-full max-w-2xl flex-1 flex-col justify-center gap-6 px-6 py-24">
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
    </main>
  );
}
