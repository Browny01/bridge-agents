import Link from 'next/link';
import { HomeLayout } from 'fumadocs-ui/layouts/home';
import { baseOptions } from '@/lib/layout.shared';

export default function NotFound() {
  return (
    <HomeLayout {...baseOptions()}>
      <div className="flex flex-1 flex-col items-center justify-center gap-3 px-4 py-24 text-center">
        <p className="text-fd-muted-foreground text-sm font-medium">404</p>
        <h1 className="text-3xl font-bold">Page not found</h1>
        <p className="text-fd-muted-foreground max-w-md">
          That page does not exist in the Bridge wiki. It may have moved. Try the search, or start from the welcome page.
        </p>
        <Link href="/" className="bg-fd-primary text-fd-primary-foreground mt-2 rounded-md px-4 py-2 text-sm font-medium">
          Back to the wiki
        </Link>
      </div>
    </HomeLayout>
  );
}
