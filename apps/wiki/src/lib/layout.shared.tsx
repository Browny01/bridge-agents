import type { BaseLayoutProps } from 'fumadocs-ui/layouts/shared';
import { githubUrl, mainSiteUrl } from './shared';

export function baseOptions(): BaseLayoutProps {
  return {
    nav: {
      title: (
        <>
          {/* eslint-disable-next-line @next/next/no-img-element */}
          <img src="/bridge-icon.png" alt="" width={24} height={24} className="rounded-md" />
          <span className="font-semibold">Bridge</span>
          <span className="text-fd-muted-foreground font-normal">Wiki</span>
        </>
      ),
      url: '/',
    },
    githubUrl,
    links: [
      { text: 'Bridge site', url: mainSiteUrl, external: true },
      { text: 'Releases', url: `${githubUrl}/releases`, external: true },
    ],
  };
}
