import { useEffect, useMemo, useState } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { api, fmtBytes, fmtDuration, providerLabel } from "../api";
import type { HistoryItem, MediaDetails, Release } from "../types";
import { ErrorBanner, Loading, Poster } from "../components";

export default function Details() {
  const { provider = "", id = "" } = useParams();
  const decodedId = decodeURIComponent(id);
  const navigate = useNavigate();
  const [details, setDetails] = useState<MediaDetails | null>(null);
  const [favorite, setFavorite] = useState(false);
  const [selectedId, setSelectedId] = useState(decodedId);
  const [season, setSeason] = useState(0);
  const [episode, setEpisode] = useState(0);
  const [releases, setReleases] = useState<Release[]>([]);
  const [warnings, setWarnings] = useState<string[]>([]);
  const [resumeItem, setResumeItem] = useState<HistoryItem | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [favBusy, setFavBusy] = useState(false);
  const [queued, setQueued] = useState<Record<number, string>>({});
  const [streamLoading, setStreamLoading] = useState(false);

  const load = async () => {
    setError("");
    try {
      const [d, f] = await Promise.all([
        api<MediaDetails>(`/api/details?provider=${encodeURIComponent(provider)}&id=${encodeURIComponent(decodedId)}`),
        api<{ items: { provider: string; subject_id: string }[] }>("/api/favorites"),
      ]);
      setDetails(d);
      setSelectedId(d.id.value);
      setFavorite(f.items.some((x) => x.provider === provider && x.subject_id === d.id.value));
      const firstSeason = d.seasons[0];
      setSeason(firstSeason?.number || 0);
      setEpisode(firstSeason?.episodes[0]?.number || 0);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not load details");
    }
  };

  useEffect(() => { void load(); }, [provider, decodedId]);

  useEffect(() => {
    if (!details) {
      setResumeItem(null);
      return;
    }
    void api<{ items: HistoryItem[] }>("/api/history")
      .then((r) => {
        setResumeItem(r.items.find((item) =>
          item.provider === provider &&
          item.subject_id === selectedId &&
          item.season === season &&
          item.episode === episode &&
          !item.completed &&
          item.progress_seconds > 5
        ) ?? null);
      })
      .catch(() => setResumeItem(null));
  }, [details, provider, selectedId, season, episode]);

  const selectedSeason = useMemo(
    () => details?.seasons.find((s) => s.number === season),
    [details, season],
  );

  useEffect(() => {
    if (!details) return;
    setStreamLoading(true);
    setError("");
    const series = details.media_type === "series" || details.seasons.length > 0;
    void api<{ releases: Release[]; warnings: string[] }>(
      `/api/streams?provider=${encodeURIComponent(provider)}&id=${encodeURIComponent(selectedId)}&season=${season}&episode=${episode}&is_series=${series}`,
    )
      .then((r) => {
        setReleases(r.releases);
        setWarnings(r.warnings);
      })
      .catch((e) => setError(e instanceof Error ? e.message : "Could not load streams"))
      .finally(() => setStreamLoading(false));
  }, [details, provider, selectedId, season, episode]);

  if (error && !details) {
    return <section><Link className="back-link" to="/">← Back</Link><ErrorBanner message={error} retry={() => void load()} /></section>;
  }
  if (!details) return <Loading />;

  const series = details.media_type === "series" || details.seasons.length > 0;

  const toggleFavorite = async () => {
    setFavBusy(true);
    setError("");
    try {
      if (favorite) {
        await api(`/api/favorites?provider=${encodeURIComponent(provider)}&subject_id=${encodeURIComponent(selectedId)}`, { method: "DELETE" });
        setFavorite(false);
      } else {
        await api("/api/favorites", { method: "POST", body: JSON.stringify({ provider, id: selectedId }) });
        setFavorite(true);
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not update favorite");
    } finally {
      setFavBusy(false);
    }
  };

  const play = async (index: number) => {
    setBusy(`play-${index}`);
    setError("");
    try {
      const response = await api<any>("/api/play", {
        method: "POST",
        body: JSON.stringify({ provider, id: selectedId, season, episode, release_index: index, title: details.title }),
      });
      navigate("/play", {
        state: {
          play: response,
          ctx: {
            provider,
            id: selectedId,
            title: details.title,
            cover_url: details.poster_url ?? null,
            stype: series ? 2 : 1,
            release_year: details.year ?? "",
            season,
            episode,
          },
        },
      });
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not start playback");
    } finally {
      setBusy(null);
    }
  };

  const download = async (index: number) => {
    setBusy(`download-${index}`);
    setError("");
    try {
      await api("/api/downloads", {
        method: "POST",
        body: JSON.stringify({ provider, id: selectedId, season, episode, release_index: index, title: details.title, is_series: series, subtitle: null }),
      });
      setQueued((q) => ({ ...q, [index]: "Download queued" }));
    } catch (e) {
      setQueued((q) => ({ ...q, [index]: e instanceof Error ? e.message : "Download failed" }));
    } finally {
      setBusy(null);
    }
  };

  return (
    <section>
      <Link className="back-link" to="/search">← Back to search</Link>
      <div className="details-hero">
        <Poster src={details.poster_url} title={details.title} className="details-poster" />
        <div>
          <p className="eyebrow">{providerLabel(provider)}</p>
          <h1>{details.title}</h1>
          <div className="meta-line">{details.year || "Year unknown"} · {details.imdb_rating ? `★ ${details.imdb_rating}` : "No rating"}{details.duration && ` · ${details.duration}`}</div>
          <div className="chips">{details.genres.map((g) => <span key={g}>{g}</span>)}</div>
          {details.director && <p><strong>Director:</strong> {details.director}</p>}
          {details.stars && <p><strong>Stars:</strong> {details.stars}</p>}
          <p className="description">{details.description || "No description available."}</p>
          <div className="details-actions">
            <button className="button secondary" disabled={favBusy} onClick={() => void toggleFavorite()}>{favorite ? "★ Remove from favorites" : "☆ Add to favorites"}</button>
            {resumeItem && releases.length > 0 && (
              <button className="button primary" disabled={busy !== null} onClick={() => void play(0)}>
                Resume from {fmtDuration(resumeItem.progress_seconds)}
              </button>
            )}
          </div>
        </div>
      </div>
      {details.dubs.length > 1 && (
        <label className="field-inline">Language
          <select value={selectedId} onChange={(e) => setSelectedId(e.target.value)}>
            {details.dubs.map((dub) => <option key={dub.subject_id} value={dub.subject_id}>{dub.label || dub.language}</option>)}
          </select>
        </label>
      )}
      {series && (
        <div className="episode-controls">
          <label>Season
            <select value={season} onChange={(e) => {
              const next = Number(e.target.value);
              setSeason(next);
              setEpisode(details.seasons.find((s) => s.number === next)?.episodes[0]?.number || 0);
            }}>
              {details.seasons.map((s) => <option key={s.number} value={s.number}>Season {s.number}</option>)}
            </select>
          </label>
          <label>Episode
            <select value={episode} onChange={(e) => setEpisode(Number(e.target.value))}>
              {selectedSeason?.episodes.map((ep) => <option key={ep.number} value={ep.number}>Episode {ep.number}{ep.title ? ` — ${ep.title}` : ""}</option>)}
            </select>
          </label>
        </div>
      )}
      {error && <ErrorBanner message={error} />}
      {warnings.map((w) => <div className="alert warning" key={w}>{w}</div>)}
      {streamLoading ? <Loading label="Finding releases…" /> : releases.length ? (
        <div className="release-list">
          {releases.map((release, index) => (
            <div className="release-row" key={`${release.filename}-${index}`}>
              <div>
                <strong>{release.quality || "?"} {release.codec || ""}</strong>
                <div className="muted">{release.language || "Original"} · {fmtBytes(release.size_bytes)} · {providerLabel(release.provider)}</div>
                <small className="filename">{release.filename}</small>
              </div>
              <div className="release-actions">
                {resumeItem && index === 0 && (
                  <button className="button primary" disabled={busy !== null} onClick={() => void play(index)}>
                    Resume
                  </button>
                )}
                <button className="button primary" disabled={busy !== null} onClick={() => void play(index)}>
                  {busy === `play-${index}` ? "Starting…" : "Play"}
                </button>
                <button className="button secondary" disabled={busy !== null} onClick={() => void download(index)}>
                  {busy === `download-${index}` ? "Queueing…" : "Download"}
                </button>
              </div>
            </div>
          ))}
        </div>
      ) : (
        <div className="empty">No releases found for this selection.{provider === "addons" && <><br /><span className="muted">Enable addons in Settings before searching addon catalogs.</span></>}</div>
      )}
    </section>
  );
}
