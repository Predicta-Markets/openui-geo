import type { MetadataRoute } from 'next';
import { siteUrl } from '@/lib/shared';
import { source } from '@/lib/source';

export const dynamic = 'force-static';

/** Every address ends in a slash, as the pages are served (see trailingSlash in next.config.mjs). */
export default function sitemap(): MetadataRoute.Sitemap {
  const pages = source.getPages().map((page) => `${page.url.replace(/\/$/, '')}/`);
  return ['/', ...pages].map((path) => ({ url: siteUrl + path }));
}
