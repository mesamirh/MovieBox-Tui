import { useCallback, useEffect, useRef, useState } from "react";
import type { CSSProperties } from "react";
import { Link, useLocation } from "react-router-dom";
import { api, fmtDuration, imgUrl, providerLabel } from "../api";
import type { HistoryItem, PlayContext, PlayResponse } from "../types";

interface HlsInstance {
  loadSource: (url: string) => void;
  attachMedia: (el: HTMLMediaElement) => void;
  destroy: () => void;
  startLoad: () => void;
  recoverMediaError: () => void;
  on: (event: string, cb: (event: unknown, data: unknown) => void) => void;
}
interface DashInstance {
  initialize: (el: HTMLVideoElement, url: string, autoPlay: boolean) => void;
  reset: () => void;
  on: (event: string, cb: (event: unknown) => void) => void;
}

const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2];
const SAVE_INTERVAL_SECS = 5;
const SKIP_SECS = 10;
const CONTROLS_TIMEOUT_MS = 2800;

function PlayIcon() {
  return <svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M8 5v14l11-7z" /></svg>;
}
function PauseIcon() {
  return <svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M6 5h4v14H6zM14 5h4v14h-4z" /></svg>;
}
function SkipIcon({ back = false, seconds = SKIP_SECS }: { back?: boolean; seconds?: number }) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path fill="currentColor" d={back ? "M12 5V1L7 6l5 5V7a5 5 0 1 1-5 5H5a7 7 0 1 0 7-7z" : "M12 5V1l5 5-5 5V7a5 5 0 1 0 5 5h2a7 7 0 1 1-7-7z"} />
      <text x="12" y="16" textAnchor="middle" fontSize="7.5" fontWeight="700" fill="currentColor">{seconds}</text>
    </svg>
  );
}
function VolumeIcon() {
  return <svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M3 9v6h4l5 4V5L7 9H3zm13.5 3a4.5 4.5 0 0 0-2.5-4.03v8.05A4.5 4.5 0 0 0 16.5 12zM14 3.23v2.06c2.89.86 5 3.54 5 6.71s-2.11 5.85-5 6.71v2.06c4.01-.91 7-4.49 7-8.77s-2.99-7.86-7-8.77z" /></svg>;
}
function MuteIcon() {
  return <svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M3 9v6h4l5 4V5L7 9H3zm18.5-.5-1.41-1.41L17 10.17l-3.09-3.09-1.41 1.41L15.59 11.6l-3.09 3.09 1.41 1.41L17 13.01l3.09 3.09 1.41-1.41-3.09-3.09 3.09-3.1z" /></svg>;
}
function FsIcon() {
  return <svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M7 14H5v5h5v-2H7v-3zm-2-4h2V7h3V5H5v5zm12 7h-3v2h5v-5h-2v3zM14 5v2h3v3h2V5h-5z" /></svg>;
}
function ExitFsIcon() {
  return <svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M5 16h3v3h2v-5H5v2zm3-8H5v2h5V5H8v3zm6 11h2v-3h3v-2h-5v5zm2-11V5h-2v5h5V8h-3z" /></svg>;
}

function mediaErrorText(video: HTMLVideoElement): string {
  const code = video.error?.code;
  switch (code) {
    case 1:
      return "The stream was aborted.";
    case 2:
      return "Network error while loading the stream. Check your connection and try again.";
    case 3:
      return "This browser cannot decode this video or audio codec.";
    case 4:
      return "This stream format or source is not supported by this browser. Try another release.";
    default:
      return "The stream failed to load. Try again or pick another release.";
  }
}

export default function Player() {
  const location = useLocation();
  const state = location.state as { play: PlayResponse; ctx: PlayContext } | null;
  if (!state?.play || !state.ctx) {
    return (
      <div className="empty">
        <h2>Nothing is playing</h2>
        <p>Open a title and choose a release first.</p>
        <Link className="button primary" to="/">Go home</Link>
      </div>
    );
  }
  return <PlayerCore key={state.play.ticket} play={state.play} ctx={state.ctx} />;
}

function PlayerCore({ play, ctx }: { play: PlayResponse; ctx: PlayContext }) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const shellRef = useRef<HTMLDivElement>(null);
  const trackRef = useRef<HTMLDivElement>(null);
  const hideTimer = useRef<number | null>(null);
  const lastSaveRef = useRef(0);
  const lastPosRef = useRef(0);
  const recordedRef = useRef(false);
  const historyLoadedRef = useRef(false);
  const resumePendingRef = useRef(false);
  const scrubbingRef = useRef(false);

  const [playing, setPlaying] = useState(false);
  const [waiting, setWaiting] = useState(true);
  const [ready, setReady] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [buffered, setBuffered] = useState(0);
  const [volume, setVolume] = useState(1);
  const [muted, setMuted] = useState(false);
  const [rate, setRate] = useState(1);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [showControls, setShowControls] = useState(true);
  const [menu, setMenu] = useState<"settings" | null>(null);
  const [fullscreen, setFullscreen] = useState(false);
  const [captions, setCaptions] = useState(Boolean(play.subtitle_url));
  const [resumeAt, setResumeAt] = useState<number | null>(null);
  const [resumeTarget, setResumeTarget] = useState<number | null>(null);
  const [showResumeToast, setShowResumeToast] = useState(true);
  const [scrubPreview, setScrubPreview] = useState<number | null>(null);
  const [hoverPreview, setHoverPreview] = useState<number | null>(null);
  const [showHelp, setShowHelp] = useState(false);

  const backUrl = `/details/${ctx.provider}/${encodeURIComponent(ctx.id)}`;

  // ---- progress persistence -------------------------------------------------

  const saveProgress = useCallback(
    (completed: boolean, keepalive = false, force = false) => {
      const video = videoRef.current;
      if (!completed && !historyLoadedRef.current) return;
      if (!completed && resumePendingRef.current) return;
      const videoDuration =
        video && Number.isFinite(video.duration) && video.duration > 0 ? video.duration : null;
      const position = completed
        ? videoDuration ?? lastPosRef.current
        : video && !video.paused && video.currentTime > 0
          ? video.currentTime
          : lastPosRef.current;
      if (!completed && !force && position < 1) return;
      const payload = {
        provider: ctx.provider,
        subject_id: ctx.id,
        title: ctx.title,
        cover_url: ctx.cover_url ?? null,
        stype: ctx.stype,
        release_year: ctx.release_year,
        season: ctx.season,
        episode: ctx.episode,
        progress_seconds: Math.max(0, Math.round(position)),
        duration_seconds: videoDuration ? Math.round(videoDuration) : null,
        completed,
      };
      void fetch("/api/history/progress", {
        method: "PUT",
        credentials: "same-origin",
        keepalive,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      }).catch(() => undefined);
    },
    [ctx],
  );

  // Load saved resume position.
  useEffect(() => {
    let cancelled = false;
    void api<{ items: HistoryItem[] }>("/api/history")
      .then((r) => {
        if (cancelled) return;
        const found = r.items.find(
          (item) =>
            item.provider === ctx.provider &&
            item.subject_id === ctx.id &&
            item.season === ctx.season &&
            item.episode === ctx.episode &&
            !item.completed &&
            item.progress_seconds > 5,
        );
        if (found && found.progress_seconds > 0) {
          resumePendingRef.current = true;
          setResumeAt(found.progress_seconds);
          setResumeTarget(found.progress_seconds);
          setShowResumeToast(true);
          window.setTimeout(() => setShowResumeToast(false), 6000);
        }
      })
      .catch(() => undefined)
      .finally(() => {
        historyLoadedRef.current = true;
      });
    return () => {
      cancelled = true;
    };
  }, [ctx]);

  // Save on unmount, page hide and tab hide.
  useEffect(() => {
    const flush = () => saveProgress(false, true);
    const onVisibility = () => {
      if (document.visibilityState === "hidden") flush();
    };
    window.addEventListener("pagehide", flush);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.removeEventListener("pagehide", flush);
      document.removeEventListener("visibilitychange", onVisibility);
      saveProgress(false);
    };
  }, [saveProgress]);

  // ---- stream setup ---------------------------------------------------------

  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;
    let cancelled = false;
    let hls: HlsInstance | null = null;
    let dash: DashInstance | null = null;
    setError(null);
    setWaiting(true);
    setReady(false);
    lastSaveRef.current = 0;

    const start = async () => {
      try {
        if (play.kind === "mp4") {
          video.src = play.stream_url;
          video.load();
        } else if (play.kind === "hls") {
          const mod = await import("hls.js");
          if (cancelled) return;
          const Hls = mod.default;
          if (Hls.isSupported()) {
            const instance = new Hls() as unknown as HlsInstance;
            hls = instance;
            instance.on(Hls.Events.ERROR, (_event, data) => {
              if (cancelled) return;
              const detail = data as { fatal?: boolean; type?: string } | null;
              if (!detail?.fatal) return;
              if (detail.type === Hls.ErrorTypes.NETWORK_ERROR) instance.startLoad();
              else if (detail.type === Hls.ErrorTypes.MEDIA_ERROR) instance.recoverMediaError();
              else setError("The HLS stream could not be loaded in this browser.");
            });
            instance.loadSource(play.stream_url);
            instance.attachMedia(video);
          } else {
            video.src = play.stream_url;
          }
        } else {
          const mod = await import("dashjs");
          if (cancelled) return;
          const instance = mod.MediaPlayer().create() as unknown as DashInstance;
          dash = instance;
          instance.on("error", (event) => {
            if (cancelled) return;
            const detail = (event as { error?: { message?: string } } | undefined)?.error?.message;
            setError(
              detail
                ? `DASH playback error: ${detail}`
                : "The DASH stream could not be loaded in this browser.",
            );
          });
          instance.initialize(video, play.stream_url, true);
        }
        if (!cancelled) void video.play().catch(() => undefined);
      } catch {
        if (!cancelled) {
          setError("This browser could not start the stream. Try another release.");
          setWaiting(false);
        }
      }
    };
    void start();

    return () => {
      cancelled = true;
      try {
        video.pause();
      } catch {
        /* ignore */
      }
      hls?.destroy();
      dash?.reset();
      video.removeAttribute("src");
      try {
        video.load();
      } catch {
        /* ignore */
      }
    };
  }, [play.kind, play.stream_url, attempt]);

  // ---- video element events -------------------------------------------------

  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;

    const onPlay = () => setPlaying(true);
    const onPause = () => {
      setPlaying(false);
      if (ready) saveProgress(false);
    };
    const onWaiting = () => setWaiting(true);
    const onPlaying = () => {
      setWaiting(false);
      setPlaying(true);
      if (!recordedRef.current) {
        recordedRef.current = true;
        saveProgress(false, false, true);
      }
    };
    const onCanPlay = () => {
      setWaiting(false);
      setReady(true);
    };
    const onLoadedMetadata = () => {
      setReady(true);
      setDuration(Number.isFinite(video.duration) ? video.duration : 0);
    };
    const onDuration = () => {
      if (Number.isFinite(video.duration)) setDuration(video.duration);
    };
    const onTimeUpdate = () => {
      const t = video.currentTime;
      lastPosRef.current = t;
      setCurrentTime(t);
      try {
        if (video.buffered.length > 0) {
          setBuffered(video.buffered.end(video.buffered.length - 1));
        }
      } catch {
        /* ignore */
      }
      if (!video.paused && t - lastSaveRef.current >= SAVE_INTERVAL_SECS) {
        lastSaveRef.current = t;
        saveProgress(false);
      }
    };
    const onProgress = () => {
      try {
        if (video.buffered.length > 0) {
          setBuffered(video.buffered.end(video.buffered.length - 1));
        }
      } catch {
        /* ignore */
      }
    };
    const onVolume = () => {
      setVolume(video.volume);
      setMuted(video.muted);
    };
    const onRate = () => setRate(video.playbackRate);
    const onEnded = () => {
      setPlaying(false);
      saveProgress(true);
    };
    const onError = () => {
      if (video.error && video.error.code === 1) return;
      setError(mediaErrorText(video));
      setWaiting(false);
    };

    video.addEventListener("play", onPlay);
    video.addEventListener("pause", onPause);
    video.addEventListener("waiting", onWaiting);
    video.addEventListener("stalled", onWaiting);
    video.addEventListener("playing", onPlaying);
    video.addEventListener("canplay", onCanPlay);
    video.addEventListener("loadedmetadata", onLoadedMetadata);
    video.addEventListener("durationchange", onDuration);
    video.addEventListener("timeupdate", onTimeUpdate);
    video.addEventListener("progress", onProgress);
    video.addEventListener("volumechange", onVolume);
    video.addEventListener("ratechange", onRate);
    video.addEventListener("ended", onEnded);
    video.addEventListener("error", onError);
    return () => {
      video.removeEventListener("play", onPlay);
      video.removeEventListener("pause", onPause);
      video.removeEventListener("waiting", onWaiting);
      video.removeEventListener("stalled", onWaiting);
      video.removeEventListener("playing", onPlaying);
      video.removeEventListener("canplay", onCanPlay);
      video.removeEventListener("loadedmetadata", onLoadedMetadata);
      video.removeEventListener("durationchange", onDuration);
      video.removeEventListener("timeupdate", onTimeUpdate);
      video.removeEventListener("progress", onProgress);
      video.removeEventListener("volumechange", onVolume);
      video.removeEventListener("ratechange", onRate);
      video.removeEventListener("ended", onEnded);
      video.removeEventListener("error", onError);
    };
  }, [saveProgress, ready]);

  // Apply saved resume position once metadata is loaded and history has arrived.
  useEffect(() => {
    const video = videoRef.current;
    if (!video || !ready || resumeTarget == null) return;
    const target = resumeTarget;
    setResumeTarget(null);
    resumePendingRef.current = false;
    const durationKnown = Number.isFinite(video.duration) && video.duration > 0;
    if (durationKnown && target >= video.duration - 5) return;
    try {
      video.currentTime = target;
      lastPosRef.current = target;
      setCurrentTime(target);
    } catch {
      /* ignore */
    }
  }, [ready, resumeTarget]);

  // Captions track mode.
  useEffect(() => {
    const video = videoRef.current;
    if (!video || !play.subtitle_url) return;
    const tracks = video.textTracks;
    for (let i = 0; i < tracks.length; i += 1) {
      tracks[i].mode = captions ? "showing" : "disabled";
    }
  }, [captions, play.subtitle_url, ready]);

  // Fullscreen state sync.
  useEffect(() => {
    const onChange = () => {
      const fullScreenElement = document.fullscreenElement;
      const active = Boolean(fullScreenElement);
      setFullscreen(active);
      const video = videoRef.current;
      if (video && fullScreenElement === video) {
        video.controls = active;
      } else if (video && !fullScreenElement) {
        video.controls = false;
      }
      if (active) {
        const video = videoRef.current;
        if (video?.paused) void video.play().catch(() => undefined);
      }
    };
    document.addEventListener("fullscreenchange", onChange);
    return () => document.removeEventListener("fullscreenchange", onChange);
  }, []);

  // ---- controls -------------------------------------------------------------

  const poke = useCallback(() => {
    setShowControls(true);
    if (hideTimer.current !== null) window.clearTimeout(hideTimer.current);
    hideTimer.current = window.setTimeout(() => {
      setShowControls(false);
      setMenu(null);
    }, CONTROLS_TIMEOUT_MS);
  }, []);

  useEffect(() => {
    if (playing) poke();
    else setShowControls(true);
    return () => {
      if (hideTimer.current !== null) {
        window.clearTimeout(hideTimer.current);
        hideTimer.current = null;
      }
    };
  }, [playing, poke]);

  const togglePlay = useCallback(() => {
    const video = videoRef.current;
    if (!video) return;
    if (video.paused || video.ended) {
      if (video.ended) video.currentTime = 0;
      void video.play().catch(() => undefined);
    } else {
      video.pause();
    }
  }, []);

  const seekTo = useCallback((time: number) => {
    const video = videoRef.current;
    if (!video) return;
    const max = Number.isFinite(video.duration) && video.duration > 0 ? video.duration : time;
    const target = Math.min(Math.max(0, time), max);
    try {
      video.currentTime = target;
    } catch {
      /* ignore */
    }
    lastPosRef.current = target;
    setCurrentTime(target);
  }, []);

  const nudge = useCallback(
    (delta: number) => {
      const video = videoRef.current;
      if (video) seekTo(video.currentTime + delta);
    },
    [seekTo],
  );

  const setVolumeTo = useCallback((value: number) => {
    const video = videoRef.current;
    if (!video) return;
    const clamped = Math.min(1, Math.max(0, value));
    video.volume = clamped;
    video.muted = clamped <= 0;
  }, []);

  const toggleMute = useCallback(() => {
    const video = videoRef.current;
    if (!video) return;
    video.muted = !video.muted;
    if (!video.muted && video.volume === 0) video.volume = 0.5;
  }, []);

  const changeRate = useCallback((value: number) => {
    const video = videoRef.current;
    if (!video) return;
    video.playbackRate = value;
  }, []);

  const toggleCaptions = useCallback(() => {
    if (!play.subtitle_url) return;
    setCaptions((current) => !current);
  }, [play.subtitle_url]);

  const toggleFullscreen = useCallback(async () => {
    const shell = shellRef.current;
    const video = videoRef.current;
    if (!shell || !video) return;
    try {
      if (document.fullscreenElement) {
        if (document.fullscreenElement === video) video.controls = false;
        await document.exitFullscreen();
        setFullscreen(false);
        return;
      }
      if (play.kind === "dash") {
        if (!video.requestFullscreen) {
          setFullscreen((current) => !current);
          return;
        }
        video.controls = true;
        await video.requestFullscreen();
        setFullscreen(true);
        return;
      }
      if (!shell.requestFullscreen) {
        setFullscreen((current) => !current);
        return;
      }
      await shell.requestFullscreen();
      setFullscreen(true);
      if (video?.paused) void video.play().catch(() => undefined);
    } catch {
      setFullscreen((current) => !current);
    }
  }, []);

  const togglePip = useCallback(async () => {
    const video = videoRef.current;
    if (!video) return;
    try {
      if (document.pictureInPictureElement) await document.exitPictureInPicture();
      else if (document.pictureInPictureEnabled) await video.requestPictureInPicture();
    } catch {
      /* ignore */
    }
  }, []);

  // Keyboard shortcuts.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "SELECT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable)
      ) {
        return;
      }
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      const video = videoRef.current;
      if (!video) return;
      const key = event.key;
      switch (key) {
        case " ":
        case "k":
        case "K":
          event.preventDefault();
          togglePlay();
          poke();
          break;
        case "ArrowLeft":
        case "j":
        case "J":
          event.preventDefault();
          nudge(-(key === "ArrowLeft" ? 5 : SKIP_SECS));
          poke();
          break;
        case "ArrowRight":
        case "l":
        case "L":
          event.preventDefault();
          nudge(key === "ArrowRight" ? 5 : SKIP_SECS);
          poke();
          break;
        case "ArrowUp":
          event.preventDefault();
          setVolumeTo((video.muted ? 0 : video.volume) + 0.05);
          if (video.muted) video.muted = false;
          poke();
          break;
        case "ArrowDown":
          event.preventDefault();
          setVolumeTo((video.muted ? 0 : video.volume) - 0.05);
          poke();
          break;
        case "m":
        case "M":
          toggleMute();
          poke();
          break;
        case "f":
        case "F":
          void toggleFullscreen();
          break;
        case "c":
        case "C":
          toggleCaptions();
          break;
        case "p":
        case "P":
          void togglePip();
          break;
        case "Home":
          event.preventDefault();
          seekTo(0);
          break;
        case "End":
          event.preventDefault();
          seekTo(video.duration || 0);
          break;
        case "?":
          setShowHelp((open) => !open);
          break;
        case "Escape":
          setMenu(null);
          setShowHelp(false);
          break;
        case ",":
          changeRate(Math.max(0.25, Math.round((video.playbackRate - 0.25) * 100) / 100));
          break;
        case ".":
          changeRate(Math.min(3, Math.round((video.playbackRate + 0.25) * 100) / 100));
          break;
        default:
          if (key >= "0" && key <= "9" && Number.isFinite(video.duration)) {
            event.preventDefault();
            seekTo((video.duration * Number(key)) / 10);
            poke();
          }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [changeRate, nudge, poke, seekTo, setVolumeTo, toggleCaptions, toggleFullscreen, toggleMute, togglePip, togglePlay]);

  // ---- seek bar -------------------------------------------------------------

  const ratioFromX = (clientX: number): number => {
    const el = trackRef.current;
    if (!el || duration <= 0) return 0;
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0) return 0;
    return Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
  };

  const onTrackDown = (event: React.PointerEvent<HTMLDivElement>) => {
    if (duration <= 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    scrubbingRef.current = true;
    setScrubPreview(ratioFromX(event.clientX) * duration);
  };
  const onTrackMove = (event: React.PointerEvent<HTMLDivElement>) => {
    if (duration <= 0) return;
    const ratio = ratioFromX(event.clientX);
    if (scrubbingRef.current) setScrubPreview(ratio * duration);
    else setHoverPreview(ratio * duration);
  };
  const onTrackUp = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!scrubbingRef.current) return;
    scrubbingRef.current = false;
    const ratio = ratioFromX(event.clientX);
    setScrubPreview(null);
    seekTo(ratio * duration);
    try {
      event.currentTarget.releasePointerCapture(event.pointerId);
    } catch {
      /* ignore */
    }
  };
  const onTrackCancel = () => {
    scrubbingRef.current = false;
    setScrubPreview(null);
  };

  // ---- derived values -------------------------------------------------------

  const displayTime = scrubPreview ?? currentTime;
  const playedPct = duration > 0 ? Math.min(100, Math.max(0, (displayTime / duration) * 100)) : 0;
  const bufferedPct = duration > 0 ? Math.min(100, Math.max(0, (buffered / duration) * 100)) : 0;
  const tipTime = scrubPreview ?? hoverPreview;
  const tipPct = duration > 0 && tipTime != null ? Math.min(100, Math.max(0, (tipTime / duration) * 100)) : 0;
  const uiVisible = showControls || !playing || menu !== null || showHelp;
  const showBigPlay = !playing && !waiting && !error;
  const effectiveVolume = muted ? 0 : volume;

  const retry = () => {
    setError(null);
    setWaiting(true);
    setAttempt((n) => n + 1);
  };

  return (
    <section className="player-page">
      <div className="player-header">
        <div>
          <p className="eyebrow">
            {providerLabel(play.provider || ctx.provider)} · <span className="badge">{play.kind.toUpperCase()}</span>
            {play.max_height ? <span className="badge">{play.max_height}p</span> : null}
          </p>
          <h1>{ctx.title || play.title}</h1>
          <small className="muted">{play.source_label}</small>
        </div>
        <div className="player-links">
          <Link className="button ghost" to={backUrl}>Details</Link>
          <Link className="button ghost" to="/library">Library</Link>
        </div>
      </div>

      <div
        ref={shellRef}
        className={`mbp-shell ${uiVisible ? "show-ui" : ""} ${fullscreen ? "is-fullscreen" : ""} ${!playing ? "is-paused" : ""}`}
        onMouseMove={poke}
        onMouseLeave={() => {
          if (playing && menu === null) setShowControls(false);
        }}
        onTouchStart={poke}
      >
        <video
          ref={videoRef}
          className="mbp-video"
          playsInline
          autoPlay
          preload="metadata"
          poster={ctx.cover_url ? imgUrl(ctx.cover_url) : undefined}
          onClick={togglePlay}
          onDoubleClick={() => void toggleFullscreen()}
        >
          {play.subtitle_url && (
            <track kind="subtitles" src={play.subtitle_url} label="Subtitles" srcLang="en" default />
          )}
        </video>

        <div className="mbp-top">
          <Link className="mbp-back" to={backUrl}>← Back</Link>
          <div className="mbp-title">
            <strong>{ctx.title || play.title}</strong>
            <small>{providerLabel(play.provider || ctx.provider)} · {play.source_label}</small>
          </div>
          <Link className="mbp-close" to={backUrl} aria-label="Close player" title="Close player">×</Link>
        </div>

        {resumeAt !== null && showResumeToast && !error && (
          <div className="mbp-toast">
            <span>Resumed from {fmtDuration(resumeAt)}</span>
            <button
              type="button"
              onClick={() => {
                seekTo(0);
                setShowResumeToast(false);
              }}
            >
              Start over
            </button>
            <button type="button" aria-label="Dismiss" onClick={() => setShowResumeToast(false)}>×</button>
          </div>
        )}

        {waiting && !error && <div className="mbp-spinner" role="status" aria-label="Buffering" />}

        {showBigPlay && (
          <button type="button" className="mbp-bigplay" aria-label="Play" onClick={togglePlay}>
            <PlayIcon />
          </button>
        )}

        {error && (
          <div className="mbp-error" role="alert">
            <strong>Playback failed</strong>
            <p>{error}</p>
            <div className="mbp-error-actions">
              <button type="button" className="button primary" onClick={retry}>Try again</button>
              <Link className="button ghost" to={backUrl}>Other releases</Link>
            </div>
          </div>
        )}

        <div className="mbp-bottom">
          <div
            ref={trackRef}
            className="mbp-track"
            role="slider"
            tabIndex={0}
            aria-label="Seek"
            aria-valuemin={0}
            aria-valuemax={Math.floor(duration || 0)}
            aria-valuenow={Math.floor(displayTime)}
            aria-valuetext={`${fmtDuration(displayTime)} of ${fmtDuration(duration || 0)}`}
            onPointerDown={onTrackDown}
            onPointerMove={onTrackMove}
            onPointerUp={onTrackUp}
            onPointerCancel={onTrackCancel}
            onPointerLeave={() => setHoverPreview(null)}
            onKeyDown={(event) => {
              if (event.key === "ArrowLeft") {
                event.preventDefault();
                event.stopPropagation();
                nudge(-5);
              } else if (event.key === "ArrowRight") {
                event.preventDefault();
                event.stopPropagation();
                nudge(5);
              }
            }}
          >
            <div className="mbp-track-bg" />
            <div className="mbp-buffered" style={{ width: `${bufferedPct}%` }} />
            <div className="mbp-played" style={{ width: `${playedPct}%` }} />
            <div className="mbp-thumb" style={{ left: `${playedPct}%` }} />
            {tipTime != null && duration > 0 && (
              <div className="mbp-tip" style={{ left: `${tipPct}%` }}>{fmtDuration(tipTime)}</div>
            )}
          </div>

          <div className="mbp-controls">
            <div className="mbp-side">
              <button type="button" className="mbp-btn" aria-label={playing ? "Pause" : "Play"} title={playing ? "Pause (Space)" : "Play (Space)"} onClick={togglePlay}>
                {playing ? <PauseIcon /> : <PlayIcon />}
              </button>
              <button type="button" className="mbp-btn" aria-label={`Back ${SKIP_SECS} seconds`} title={`Back ${SKIP_SECS}s (J)`} onClick={() => nudge(-SKIP_SECS)}>
                <SkipIcon back />
              </button>
              <button type="button" className="mbp-btn" aria-label={`Forward ${SKIP_SECS} seconds`} title={`Forward ${SKIP_SECS}s (L)`} onClick={() => nudge(SKIP_SECS)}>
                <SkipIcon />
              </button>
              <div className="mbp-volume">
                <button type="button" className="mbp-btn" aria-label={muted ? "Unmute" : "Mute"} title="Mute (M)" onClick={toggleMute}>
                  {effectiveVolume === 0 ? <MuteIcon /> : <VolumeIcon />}
                </button>
                <input
                  className="mbp-vol"
                  type="range"
                  min={0}
                  max={1}
                  step={0.01}
                  value={effectiveVolume}
                  aria-label="Volume"
                  onChange={(event) => {
                    const value = Number(event.target.value);
                    const video = videoRef.current;
                    if (video && video.muted && value > 0) video.muted = false;
                    setVolumeTo(value);
                  }}
                  style={{ "--vol": `${effectiveVolume * 100}%` } as CSSProperties}
                />
              </div>
              <span className="mbp-time">
                {fmtDuration(displayTime)} <span className="mbp-sep">/</span> {fmtDuration(duration || 0)}
              </span>
            </div>

            <div className="mbp-side mbp-side-right">
              {play.subtitle_url && (
                <button
                  type="button"
                  className={`mbp-btn mbp-cc ${captions ? "on" : ""}`}
                  aria-label={captions ? "Turn subtitles off" : "Turn subtitles on"}
                  aria-pressed={captions}
                  title="Subtitles (C)"
                  onClick={toggleCaptions}
                >
                  CC
                </button>
              )}
              <div className="mbp-menu-wrap">
                <button
                  type="button"
                  className={`mbp-btn mbp-text-btn ${menu === "settings" ? "on" : ""}`}
                  aria-label="Playback settings"
                  aria-expanded={menu === "settings"}
                  title="Speed and settings"
                  onClick={() => setMenu(menu === "settings" ? null : "settings")}
                >
                  {rate !== 1 ? `${rate}x` : "Settings"}
                </button>
                {menu === "settings" && (
                  <div className="mbp-menu" role="menu">
                    <div className="mbp-menu-label">Playback speed</div>
                    <div className="mbp-speeds">
                      {SPEEDS.map((speed) => (
                        <button
                          type="button"
                          key={speed}
                          role="menuitemradio"
                          aria-checked={rate === speed}
                          className={rate === speed ? "active" : ""}
                          onClick={() => changeRate(speed)}
                        >
                          {speed}x
                        </button>
                      ))}
                    </div>
                    {play.subtitle_url && (
                      <button type="button" role="menuitemcheckbox" aria-checked={captions} className="mbp-menu-row" onClick={toggleCaptions}>
                        Subtitles <span>{captions ? "On" : "Off"}</span>
                      </button>
                    )}
                    <button type="button" role="menuitem" className="mbp-menu-row" onClick={() => void togglePip()}>
                      Picture in picture
                    </button>
                    <button type="button" role="menuitem" className="mbp-menu-row" onClick={() => setShowHelp(true)}>
                      Keyboard shortcuts <span>?</span>
                    </button>
                  </div>
                )}
              </div>
              <button type="button" className="mbp-btn mbp-text-btn" aria-label="Picture in picture" title="Picture in picture (P)" onClick={() => void togglePip()}>
                PiP
              </button>
              <button type="button" className="mbp-btn" aria-label={fullscreen ? "Exit fullscreen" : "Fullscreen"} title="Fullscreen (F)" onClick={() => void toggleFullscreen()}>
                {fullscreen ? <ExitFsIcon /> : <FsIcon />}
              </button>
            </div>
          </div>
        </div>

        {showHelp && (
          <div className="mbp-help" role="dialog" aria-label="Keyboard shortcuts" onClick={() => setShowHelp(false)}>
            <div className="mbp-help-card" onClick={(event) => event.stopPropagation()}>
              <div className="mbp-help-head">
                <strong>Keyboard shortcuts</strong>
                <button type="button" className="mbp-btn" aria-label="Close shortcuts" onClick={() => setShowHelp(false)}>×</button>
              </div>
              <dl>
                <dt>Space / K</dt><dd>Play or pause</dd>
                <dt>← / →</dt><dd>Seek 5 seconds</dd>
                <dt>J / L</dt><dd>Seek 10 seconds</dd>
                <dt>↑ / ↓</dt><dd>Volume</dd>
                <dt>M</dt><dd>Mute</dd>
                <dt>F</dt><dd>Fullscreen</dd>
                <dt>C</dt><dd>Subtitles</dd>
                <dt>P</dt><dd>Picture in picture</dd>
                <dt>, / .</dt><dd>Speed down / up</dd>
                <dt>0–9</dt><dd>Jump to percent</dd>
                <dt>Home / End</dt><dd>Start / end</dd>
              </dl>
            </div>
          </div>
        )}
      </div>

      <div className="mbp-foot">
        <span>
          <span className="badge">{play.kind.toUpperCase()}</span> {providerLabel(play.provider || ctx.provider)} · {play.source_label}
          {play.max_height ? ` · ${play.max_height}p` : ""}
        </span>
        {play.kind === "dash" && (
          <span className="muted">DASH/HEVC stream. If the picture stays black or silent, the browser lacks HEVC support — pick another release.</span>
        )}
      </div>
    </section>
  );
}
