import { createMDX } from 'fumadocs-mdx/next';

const withMDX = createMDX();

// Empty on the custom domain (the site is at the root). On a github.io project address the workflow would set DOCS_BASE_PATH=/<repo>.
// Locally and in `next dev` it is empty and the site is served from /.
const basePath = process.env.DOCS_BASE_PATH ?? '';

/** @type {import('next').NextConfig} */
const config = {
  output: 'export',
  reactStrictMode: true,
  trailingSlash: true,
  images: { unoptimized: true },
  basePath,
  env: { NEXT_PUBLIC_BASE_PATH: basePath },
};

export default withMDX(config);
