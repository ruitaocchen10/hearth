import { siAirtable, siAtlassian, siBuffer, siDropbox, siMiro, siStripe, siZapier, siFigma, siGithub, siLinear, siNotion, siSentry, siSupabase, siVercel, type SimpleIcon } from "simple-icons";

/** Logos from Simple Icons, bundled with the app: matched by the server's host. */
const BY_HOST: [string, SimpleIcon][] = [
  ["vercel.com", siVercel],
  ["atlassian.com", siAtlassian],
  ["buffer.com", siBuffer],
  ["zapier.com", siZapier],
  ["stripe.com", siStripe],
  ["airtable.com", siAirtable],
  ["dropbox.com", siDropbox],
  ["miro.com", siMiro],
  ["figma.com", siFigma],
  ["supabase.com", siSupabase],
  ["linear.app", siLinear],
  ["notion.com", siNotion],
  ["sentry.dev", siSentry],
  ["githubcopilot.com", siGithub],
  ["github.com", siGithub],
];

function iconFor(url: string | null, name: string): SimpleIcon | null {
  if (url) {
    const host = url.replace(/^https?:\/\//, "").replace(/[/:].*$/, "");
    const hit = BY_HOST.find(([h]) => host === h || host.endsWith(`.${h}`));
    if (hit) return hit[1];
  }
  // Catalog entries without a server yet (GitHub) match by name.
  return BY_HOST.find(([, icon]) => icon.title.toLowerCase() === name.toLowerCase())?.[1] ?? null;
}

export function BrandLogo({ url, name, size = 32 }: { url: string | null; name: string; size?: number }) {
  const icon = iconFor(url, name);
  return (
    <span className="logo-tile" style={{ width: size, height: size }} aria-hidden="true">
      {icon ? (
        <svg viewBox="0 0 24 24" width={size * 0.56} height={size * 0.56} fill={`#${icon.hex}`}>
          <path d={icon.path} />
        </svg>
      ) : (
        <span className="logo-tile__letter" style={{ fontSize: size * 0.42 }}>{name.trim().charAt(0).toUpperCase() || "?"}</span>
      )}
    </span>
  );
}
