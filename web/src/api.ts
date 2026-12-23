export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

export async function api<T>(path: string, init: RequestInit = {}): Promise<T> {
  const headers: Record<string, string> = {
    ...((init.headers as Record<string, string> | undefined) ?? {}),
  };
  if (init.body && !headers["Content-Type"]) {
    headers["Content-Type"] = "application/json";
  }
  const res = await fetch(path, { credentials: "same-origin", ...init, headers });
  const text = await res.text();
  let data: unknown = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = null;
  }
  if (!res.ok) {
    if (res.status === 401) {
      window.dispatchEvent(new Event("mb:unauthorized"));
    }
    const message =
      (data as { error?: string } | null)?.error ?? `HTTP ${res.status}`;
    throw new ApiError(res.status, message);
  }
  return data as T;
}

export function imgUrl(url?: string | null): string {
  return url ? `/api/image?url=${encodeURIComponent(url)}` : "";
}

export function fmtBytes(bytes?: number | null): string {
  if (bytes == null) return "?";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index += 1;
  }
  return `${value.toFixed(index ? 1 : 0)} ${units[index]}`;
}

export function fmtDuration(totalSeconds: number): string {
  const secs = Math.max(0, Math.floor(totalSeconds || 0));
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  const s = secs % 60;
  const mm = String(m).padStart(2, "0");
  const ss = String(s).padStart(2, "0");
  return h > 0 ? `${h}:${mm}:${ss}` : `${m}:${ss}`;
}

const PROVIDER_LABELS: Record<string, string> = {
  moviebox: "MovieBox",
  fourkhdhub: "4KHDHub",
  dramachi: "Dramachi",
  bdix_circleftp: "CircleFTP (BDIX)",
  bdix_dhakaflix: "DhakaFlix (BDIX)",
  addons: "Addons",
};

export function providerLabel(id: string): string {
  return PROVIDER_LABELS[id] ?? id;
}

export function jobStateName(job: DownloadJobLike): string {
  return job.state.state;
}

interface DownloadJobLike {
  state: { state: string };
}
