import { source } from '@/lib/source';
import { DocsBody, DocsDescription, DocsPage, DocsTitle } from 'fumadocs-ui/layouts/docs/page';
import { notFound } from 'next/navigation';
import { getMDXComponents } from '@/components/mdx';
import type { Metadata } from 'next';
import { createRelativeLink } from 'fumadocs-ui/mdx';
import { appName, gitConfig, siteDescription, siteUrl } from '@/lib/shared';

export default async function Page(props: PageProps<'/[[...slug]]'>) {
  const params = await props.params;
  const page = source.getPage(params.slug);
  if (!page) notFound();

  const { body: MDX, toc } = await page.data.load();
  const wikiPath = page.path === 'index.mdx' ? 'README.md' : page.path.replace(/\.mdx$/, '.md');

  return (
    <DocsPage toc={toc}>
      <DocsTitle>{page.data.title}</DocsTitle>
      <DocsDescription>{page.data.description}</DocsDescription>
      <DocsBody>
        <MDX components={getMDXComponents({ a: createRelativeLink(source, page) })} />
      </DocsBody>
      <a
        href={`https://github.com/${gitConfig.user}/${gitConfig.repo}/edit/${gitConfig.branch}/wiki/${wikiPath}`}
        className="text-fd-muted-foreground hover:text-fd-foreground mt-8 inline-block text-sm underline"
        rel="noreferrer"
      >
        Edit this page on GitHub
      </a>
    </DocsPage>
  );
}

export async function generateStaticParams() {
  return source.generateParams();
}

export async function generateMetadata(props: PageProps<'/[[...slug]]'>): Promise<Metadata> {
  const params = await props.params;
  const page = source.getPage(params.slug);
  if (!page) notFound();
  const isHome = page.url === '/';
  const title = isHome ? `${appName}: Bridge documentation` : page.data.title;
  const description = page.data.description ?? siteDescription;
  return {
    title: isHome ? { absolute: title } : page.data.title,
    description,
    alternates: { canonical: `${siteUrl}${page.url === '/' ? '' : page.url}` },
    openGraph: {
      type: 'article',
      title,
      description,
      url: `${siteUrl}${page.url === '/' ? '' : page.url}`,
      siteName: appName,
      images: [{ url: '/og.png', width: 1200, height: 630 }],
    },
    twitter: { card: 'summary_large_image', title, description, images: ['/og.png'] },
  };
}
