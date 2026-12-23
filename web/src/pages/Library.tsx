import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { api, fmtDuration, providerLabel } from "../api";
import type { FavoriteItem, HistoryItem } from "../types";
import { Empty, ErrorBanner, Loading, Poster } from "../components";

function formatHistoryTimestamp(timestamp: number): string {
  if (!timestamp) return "Unknown time";
  const millis = timestamp < 100_000_000_000 ? timestamp * 1000 : timestamp;
  return new Intl.DateTimeFormat(undefined, {
    year: "numeric",
    month: "short",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  }).format(new Date(millis));
}

export default function Library() {
  const navigate = useNavigate();
  const [tab, setTab] = useState<"history" | "favorites">("history");
  const [history, setHistory] = useState<HistoryItem[]>([]);
  const [favorites, setFavorites] = useState<FavoriteItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");

  const load = async () => {
    setLoading(true);
    try {
      const [h, f] = await Promise.all([
        api<{ items: HistoryItem[] }>("/api/history"),
        api<{ items: FavoriteItem[] }>("/api/favorites"),
      ]);
      setHistory(h.items);
      setFavorites(f.items);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not load library");
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => { void load(); }, [tab]);

  const removeHistory = async (item: HistoryItem) => {
    try {
      await api(`/api/history?provider=${encodeURIComponent(item.provider)}&subject_id=${encodeURIComponent(item.subject_id)}&season=${item.season}&episode=${item.episode}`, { method: "DELETE" });
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not delete history");
    }
  };

  const clear = async () => {
    if (!window.confirm("Clear this library list?")) return;
    try {
      await api(tab === "history" ? "/api/history/all" : "/api/favorites/all", { method: "DELETE" });
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not clear library");
    }
  };

  if (loading) return <Loading />;

  return (
    <section>
      <div className="page-heading">
        <div><p className="eyebrow">Your collection</p><h1>Library</h1></div>
        <button className="button danger" onClick={() => void clear()}>Clear all</button>
      </div>
      <div className="tabs">
        <button className={tab === "history" ? "active" : ""} onClick={() => setTab("history")}>History</button>
        <button className={tab === "favorites" ? "active" : ""} onClick={() => setTab("favorites")}>Favorites</button>
      </div>
      {error && <ErrorBanner message={error} />}
      {tab === "history" ? history.length ? (
        <div className="library-list">
          {history.map((item) => (
            <div className="library-row" key={`${item.provider}:${item.subject_id}:${item.season}:${item.episode}`}>
              <button className="row-main" onClick={() => navigate(`/details/${item.provider}/${encodeURIComponent(item.subject_id)}`)}>
                <Poster src={item.cover_url} title={item.title} />
                <span>
                  <strong>{item.title}</strong>
                  <small>{providerLabel(item.provider)}{item.stype === 2 || item.season > 0 ? ` · S${String(item.season).padStart(2, "0")}E${String(item.episode).padStart(2, "0")}` : ""}</small>
                  {item.duration_seconds ? (
                    <>
                      <div className="progress"><span style={{ width: `${Math.min(100, item.progress_seconds / item.duration_seconds * 100)}%` }} /></div>
                      <small>{fmtDuration(item.progress_seconds)} / {fmtDuration(item.duration_seconds)}</small>
                    </>
                  ) : null}
                  <small className="muted">{formatHistoryTimestamp(item.timestamp)}</small>
                </span>
              </button>
              <span className="row-actions">
                <span className={item.completed ? "success" : "muted"}>{item.completed ? "Completed" : "In progress"}</span>
                <button className="button danger" onClick={() => void removeHistory(item)}>Delete</button>
              </span>
            </div>
          ))}
        </div>
      ) : <Empty>No watch history yet.</Empty> : favorites.length ? (
        <div className="library-list">
          {favorites.map((item) => (
            <div className="library-row" key={`${item.provider}:${item.subject_id}`}>
              <button className="row-main" onClick={() => navigate(`/details/${item.provider}/${encodeURIComponent(item.subject_id)}`)}>
                <Poster src={item.cover_url} title={item.title} />
                <span><strong>{item.title}</strong><small>{providerLabel(item.provider)} · {item.release_year || "Year unknown"}</small></span>
              </button>
              <button className="button danger" onClick={async () => {
                try {
                  await api(`/api/favorites?provider=${encodeURIComponent(item.provider)}&subject_id=${encodeURIComponent(item.subject_id)}`, { method: "DELETE" });
                  await load();
                } catch (e) {
                  setError(e instanceof Error ? e.message : "Could not remove favorite");
                }
              }}>Remove</button>
            </div>
          ))}
        </div>
      ) : <Empty>No favorites yet.</Empty>}
    </section>
  );
}
