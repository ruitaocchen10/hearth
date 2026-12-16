import { useEffect, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { mediaApi, type Attachment } from "../api";
import { Icon } from "./Icon";

const IMAGE_EXT = ["png", "jpg", "jpeg", "gif", "webp", "svg"];
const VIDEO_EXT = ["mp4", "mov", "m4v", "webm"];
/** What can be attached; SVG only shows in answers. */
export const ATTACH_EXT = [...IMAGE_EXT.filter((e) => e !== "svg"), ...VIDEO_EXT];

const extOf = (p: string) => p.split(/[?#]/)[0].split(".").pop()?.toLowerCase() ?? "";
export const mediaKind = (p: string): "image" | "video" | null =>
  IMAGE_EXT.includes(extOf(p)) ? "image" : VIDEO_EXT.includes(extOf(p)) ? "video" : null;
const isRemote = (p: string) => /^https?:\/\//i.test(p);
const safeDecode = (s: string) => {
  try {
    return decodeURI(s);
  } catch {
    return s;
  }
};
const fileName = (p: string) => p.split(/[?#]/)[0].split("/").pop() || p;

/** A picture or video from this Mac or the web. A click opens it large. */
export function MediaItem({ src, path, alt, small }: { src: string; path?: string; alt?: string; small?: boolean }) {
  const [open, setOpen] = useState(false);
  const kind = mediaKind(path ?? src) ?? "image";
  const label = alt || fileName(path ?? src);
  return (
    <>
      {kind === "video" && !small ? (
        <video className="media__video" src={src} controls preload="metadata" aria-label={label} />
      ) : (
        <button className="media__thumb" onClick={() => setOpen(true)} title={label} aria-label={`Open ${label}`}>
          {kind === "video" ? <video src={src} preload="metadata" muted /> : <img src={src} alt={label} loading="lazy" />}
          {kind === "video" && <span className="media__badge">Video</span>}
        </button>
      )}
      {open && <Lightbox src={src} kind={kind} path={path} label={label} onClose={() => setOpen(false)} />}
    </>
  );
}

function Lightbox({ src, kind, path, label, onClose }: {
  src: string; kind: "image" | "video"; path?: string; label: string; onClose: () => void;
}) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [onClose]);
  return (
    <div className="lightbox" role="dialog" aria-label={label} onClick={onClose}>
      <div className="lightbox__body" onClick={(e) => e.stopPropagation()}>
        {kind === "video" ? <video src={src} controls autoPlay /> : <img src={src} alt={label} />}
        <div className="lightbox__bar">
          <span className="lightbox__name">{label}</span>
          {path && <button className="btn btn--small" onClick={() => revealItemInDir(path)}>Show in Finder</button>}
          <button className="btn btn--small" onClick={onClose}>Close</button>
        </div>
      </div>
    </div>
  );
}

/** An attachment waiting in the composer, or sent with a prompt. */
export function AttachmentChip({ a, onRemove }: { a: Attachment; onRemove?: () => void }) {
  return (
    <span className="attachment">
      <MediaItem src={convertFileSrc(a.path)} path={a.path} alt={a.name} small />
      {onRemove && (
        <button className="attachment__remove" onClick={onRemove} aria-label={`Remove ${a.name}`}>
          <Icon name="x" size={12} stroke={2.4} />
        </button>
      )}
    </span>
  );
}

/** An image in an answer's markdown: from the web as is, from this Mac once
 *  Hearth has checked the file exists (relative paths are from the task folder). */
export function AnswerImage({ src, alt, cwd }: { src?: string; alt?: string; cwd: string }) {
  const [local, setLocal] = useState<string | null>(null);
  const remote = !!src && (isRemote(src) || src.startsWith("data:image/"));
  useEffect(() => {
    if (!src || remote) return;
    let live = true;
    mediaApi.find(cwd, [safeDecode(src)]).then((f) => live && setLocal(f[0] ?? null)).catch(() => {});
    return () => {
      live = false;
    };
  }, [src, cwd, remote]);
  if (!src) return null;
  if (remote) return <MediaItem src={src} alt={alt} />;
  if (!local) return <span className="muted small">[{alt || src}]</span>;
  return <MediaItem src={convertFileSrc(local)} path={local} alt={alt} />;
}

/** Paths and links to pictures and videos that an answer mentions in its text,
 *  not counting ones it already shows as markdown images. */
export function mentionedMedia(text: string): { local: string[]; remote: string[] } {
  const shown = new Set([...text.matchAll(/!\[[^\]]*\]\(\s*<?([^)\s>]+)/g)].map((m) => m[1]));
  const ext = [...IMAGE_EXT, ...VIDEO_EXT].join("|");
  const remote = new Set<string>();
  for (const m of text.matchAll(new RegExp(`https?://[^\\s<>()\\[\\]"'\`]+\\.(?:${ext})(?:\\?[^\\s<>()\\[\\]"'\`]*)?`, "gi"))) {
    const url = m[0].replace(/[.,;:!?]+$/, "");
    if (!shown.has(url)) remote.add(url);
  }
  const local = new Set<string>();
  const pathRe = new RegExp(`(?:^|[\\s\`(\\["'])((?:~|\\.{1,2})?/?[^\\s\`()\\[\\]"'<>:]*\\.(?:${ext}))(?=$|[\\s\`)\\]"'.,:;!?])`, "gim");
  for (const m of text.matchAll(pathRe)) {
    if (!shown.has(m[1]) && !m[1].startsWith("//")) local.add(m[1]);
  }
  return { local: [...local], remote: [...remote] };
}

/** The pictures and videos an answer points to, shown under it once it's finished. */
export function AnswerMedia({ text, cwd, finished }: { text: string; cwd: string; finished: boolean }) {
  const [found, setFound] = useState<string[]>([]);
  const { local, remote } = mentionedMedia(text);
  const key = local.join("\n");
  useEffect(() => {
    if (!finished || !key) return setFound([]);
    let live = true;
    mediaApi.find(cwd, key.split("\n")).then((f) => live && setFound(f)).catch(() => {});
    return () => {
      live = false;
    };
  }, [finished, key, cwd]);
  if (!finished || (!found.length && !remote.length)) return null;
  return (
    <div className="media" aria-label="Pictures and videos in this answer">
      {found.map((p) => (
        <MediaItem key={p} src={convertFileSrc(p)} path={p} />
      ))}
      {remote.slice(0, 6).map((u) => (
        <MediaItem key={u} src={u} />
      ))}
    </div>
  );
}
