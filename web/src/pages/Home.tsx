import { useCallback, useEffect, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { api, fmtDuration } from "../api";
import type { CatalogItem, HistoryItem } from "../types";
import { CatalogCard, Empty, ErrorBanner, Loading, Pagination } from "../components";

const tabs = [["2", "Home"], ["1", "Movies"], ["3", "Series"], ["4", "Anime"]];

export default function Home() {
  const navigate = useNavigate();
  const [tab, setTab] = useState("2");
  const [page, setPage] = useState(1);
  const [items, setItems] = useState<CatalogItem[]>([]);
  const [source, setSource] = useState("moviebox");
  const [history, setHistory] = useState<HistoryItem[]>([]);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [resumeBusy, setResumeBusy] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const r = await api<{ items: CatalogItem[]; source?: string }>(`/api/home?tab=${tab}&page=${page}`);
      setItems(r.items);
      setSource(r.source ?? "moviebox");
    } catch (e) {
      setItems([]);
      setError(e instanceof Error ? e.message : "Could not load home");
    } finally {
      setLoading(false);
    }
  }, [tab, page]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    void api<{ items: HistoryItem[] }>("/api/history")
      .then((r) => setHistory(r.items.filter((item) => !item.completed && item.progress_seconds > 0).slice(0, 12)))
      .catch(() => undefined);
  }, []);

  const changeTab = (value: string) => {
    setTab(value);
    setPage(1);
  };

  const resume = async (item: HistoryItem) => {
    const key = `${item.provider}:${item.subject_id}:${item.season}:${item.episode}`;
    setResumeBusy(key);
    setError("");
    try {
      const series = item.stype === 2 || item.season > 0;
      const streams = await api<{ releases: { [key: string]: unknown }[] }>(
        `/api/streams?provider=${encodeURIComponent(item.provider)}&id=${encodeURIComponent(item.subject_id)}&season=${item.season}&episode=${item.episode}&is_series=${series}`,
      );
      if (!streams.releases.length) throw new Error("No releases found");
      const play = await api<any>("/api/play", {
        method: "POST",
        body: JSON.stringify({
          provider: item.provider,
          id: item.subject_id,
          season: item.season,
          episode: item.episode,
          release_index: 0,
          title: item.title,
        }),
      });
      navigate("/play", {
        state: {
          play,
          ctx: {
            provider: item.provider,
            id: item.subject_id,
            title: item.title,
            cover_url: item.cover_url ?? null,
            stype: item.stype,
            release_year: item.release_year,
            season: item.season,
            episode: item.episode,
          },
        },
      });
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not resume playback");
    } finally {
      setResumeBusy(null);
    }
  };

  return (
    <section>
      <div className="page-heading">
        <div>
          <p className="eyebrow">Discover</p>
          <h1>What are you watching?</h1>
        </div>
      </div>

      <div className="tabs">
        {tabs.map(([value, label]) => (
          <button
            key={value}
            type="button"
            className={tab === value ? "active" : ""}
            onClick={() => changeTab(value)}
          >
            {label}
          </button>
        ))}
      </div>

      {tab === "2" && page === 1 && history.length > 0 && (
        <section className="continue-section">
          <div className="section-head">
            <h2>Continue watching</h2>
            <Link to="/library">View all</Link>
          </div>
          <div className="continue-grid">
            {history.map((item) => {
              const pct = item.duration_seconds ? Math.min(100, Math.max(0, (item.progress_seconds / item.duration_seconds) * 100)) : 0;
              return (
                <div className="continue-card" key={`${item.provider}:${item.subject_id}:${item.season}:${item.episode}`}>
                  <CatalogCard
                    item={{
                      id: { provider: item.provider, value: item.subject_id },
                      title: item.title,
                      media_type: item.stype === 2 || item.season > 0 ? "series" : "movie",
                      year: item.release_year || null,
                      poster_url: item.cover_url ?? null,
                    }}
                  />
                  <button
                    type="button"
                    className="continue-resume"
                    disabled={resumeBusy !== null}
                    onClick={() => void resume(item)}
                  >
                    {resumeBusy === `${item.provider}:${item.subject_id}:${item.season}:${item.episode}` ? "Starting…" : "Resume"}
                  </button>
                  <div className="progress"><span style={{ width: `${item.duration_seconds ? pct : 0}%` }} /></div>
                  <small className="continue-time">
                    {fmtDuration(item.progress_seconds)}
                    {item.duration_seconds ? ` / ${fmtDuration(item.duration_seconds)}` : ""}
                    {item.stype === 2 || item.season > 0 ? ` · S${String(item.season).padStart(2, "0")}E${String(item.episode).padStart(2, "0")}` : ""}
                  </small>
                </div>
              );
            })}
          </div>
        </section>
      )}
      {error && <ErrorBanner message={error} retry={() => void load()} />}
      {!loading && !error && source === "fourkhdhub" && (
        <p className="muted">MovieBox is unavailable. Showing the 4KHDHub catalog.</p>
      )}
      {loading ? (
        <Loading />
      ) : items.length ? (
        <>
          <div className="poster-grid">
            {items.map((item) => (
              <CatalogCard key={`${item.id.provider}:${item.id.value}`} item={item} />
            ))}
          </div>
          <Pagination page={page} onPage={setPage} hasNext={page < 50 && (source === "moviebox" || items.length >= 18)} />
        </>
      ) : (
        !error && <Empty>No titles found for this tab.</Empty>
      )}
    </section>
  );
}
