import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { imgUrl, providerLabel } from "./api";
import type { CatalogItem } from "./types";

export function Poster({ src, title, className = "" }: { src?: string | null; title: string; className?: string }) {
  const [failed, setFailed] = useState(false);
  const initials = title.split(/\s+/).map((word) => word[0]).join("").slice(0, 2).toUpperCase();
  return <div className={`poster ${className}`}>
    {src && !failed ? <img src={imgUrl(src)} alt="" loading="lazy" onError={() => setFailed(true)} /> : <span>{initials || "MB"}</span>}
  </div>;
}

export function CatalogCard({ item }: { item: CatalogItem }) {
  const navigate = useNavigate();
  return <button className="catalog-card" onClick={() => navigate(`/details/${item.id.provider}/${encodeURIComponent(item.id.value)}`)}>
    <Poster src={item.poster_url} title={item.title} />
    <strong>{item.title}</strong>
    <div className="card-meta"><span>{item.year || "—"}</span><span className="badge">{item.media_type}</span><span>{providerLabel(item.id.provider)}</span></div>
  </button>;
}

export function ErrorBanner({ message, retry }: { message: string; retry?: () => void }) {
  return <div className="alert danger"><span>{message}</span>{retry && <button className="button ghost" onClick={retry}>Retry</button>}</div>;
}

export function Loading({ label = "Loading…" }: { label?: string }) { return <div className="loading">{label}</div>; }
export function Empty({ children }: { children: React.ReactNode }) { return <div className="empty">{children}</div>; }
export function Pagination({ page, onPage, hasNext = true }: { page: number; onPage: (page: number) => void; hasNext?: boolean }) {
  return <div className="pagination"><button className="button ghost" disabled={page <= 1} onClick={() => onPage(page - 1)}>Previous</button><span>Page {page}</span><button className="button ghost" disabled={!hasNext} onClick={() => onPage(page + 1)}>Next</button></div>;
}
