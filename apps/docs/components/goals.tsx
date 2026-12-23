import Link from 'next/link';

const goals = [
  ['/docs/use-with-openui/', 'Add maps to an OpenUI app', 'Merge the geo components into your library, then render the answer as usual.'],
  ['/docs/use-in-your-app/', 'Put a map in a React app', 'Use the same components as plain React, with no model involved.'],
  ['/docs/use-with-agents/', 'Give an agent geo tools', 'Connect Claude, an OpenAI-compatible model or any MCP client.'],
  ['/docs/vector-and-raster-maps/', 'Map your own files', 'Register a GeoParquet or a GeoTIFF and draw it, with a worked example.'],
  ['/docs/projection-contract/', 'Show a forecast beside real data', 'Register values you computed. They always look different from observed ones.'],
  ['/docs/geographies/', 'Match place names to boundaries', 'Turn a spreadsheet of county names into areas on a map.'],
] as const;

export function Goals() {
  return (
    <div className="not-prose @container">
      <ul className="grid gap-x-10 @2xl:grid-cols-2">
        {goals.map(([href, title, text]) => (
          <li key={href} className="border-t">
            <Link
              href={href}
              className="group block rounded-sm py-4 no-underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#00804c]"
            >
              <span className="font-medium underline-offset-4 group-hover:underline">{title}</span>
              <span className="mt-1 block text-sm text-fd-muted-foreground">{text}</span>
            </Link>
          </li>
        ))}
      </ul>
    </div>
  );
}
