export type MediaType = "movie" | "series";

export interface ProviderMediaId {
  provider: string;
  value: string;
}

export interface CatalogItem {
  id: ProviderMediaId;
  title: string;
  media_type: MediaType;
  year?: string | null;
  poster_url?: string | null;
  season_count?: number | null;
}

export interface Episode {
  season: number;
  number: number;
  title?: string | null;
  overview?: string | null;
}

export interface Season {
  number: number;
  episodes: Episode[];
}

export interface AudioTrackOption {
  subject_id: string;
  language: string;
  label: string;
}

export interface MediaDetails {
  id: ProviderMediaId;
  title: string;
  media_type: MediaType;
  year?: string | null;
  description?: string | null;
  tagline?: string | null;
  imdb_rating?: string | null;
  director?: string | null;
  stars?: string | null;
  prints?: string | null;
  audios?: string | null;
  poster_url?: string | null;
  duration?: string | null;
  genres: string[];
  seasons: Season[];
  dubs: AudioTrackOption[];
}

export interface SourceMirror {
  label: string;
  resolver_url: string;
  headers: [string, string][];
  direct_file: boolean;
}

export interface Release {
  provider: string;
  filename: string;
  quality?: string | null;
  codec?: string | null;
  language?: string | null;
  size_bytes?: number | null;
  season?: number | null;
  episode?: number | null;
  mirrors: SourceMirror[];
  resource_id?: string | null;
}

export interface PlayResponse {
  ticket: string;
  kind: "mp4" | "dash" | "hls";
  stream_url: string;
  subtitle_url?: string | null;
  title: string;
  provider: string;
  source_label: string;
  max_height?: number | null;
}

export interface PlayContext {
  provider: string;
  id: string;
  title: string;
  cover_url?: string | null;
  stype: number;
  release_year: string;
  season: number;
  episode: number;
}

export interface ProviderInfo {
  id: string;
  label: string;
  enabled: boolean;
  available: boolean;
}

export interface Config {
  auto_update: boolean;
  active_mode: string;
  active_provider: string;
  active_theme: string;
  moviebox_enabled: boolean;
  fourkhdhub_enabled: boolean;
  dramachi_enabled: boolean;
  bdix_circleftp_enabled: boolean;
  bdix_dhakaflix_enabled: boolean;
  streaming_enabled: boolean;
  tv_enabled: boolean;
  addons_enabled: boolean;
  default_player?: string | null;
  download_dir?: string | null;
}

export interface HistoryItem {
  provider: string;
  subject_id: string;
  title: string;
  cover_url?: string | null;
  stype: number;
  release_year: string;
  season: number;
  episode: number;
  timestamp: number;
  duration_seconds?: number | null;
  progress_seconds: number;
  completed: boolean;
  stream_filename?: string | null;
}

export interface FavoriteItem {
  provider: string;
  subject_id: string;
  title: string;
  cover_url?: string | null;
  stype: number;
  release_year: string;
  added_at: number;
}

export interface DownloadJob {
  id: string;
  title: string;
  provider: string;
  filename: string;
  state:
    | { state: "resolving" | "downloading" | "paused" | "completed" | "cancelled" }
    | { state: "failed"; message: string };
  downloaded: number;
  total?: number | null;
  percent?: number | null;
  speed_bps: number;
  created_at: number;
  error?: string | null;
  subtitle?: string | null;
  can_pause: boolean;
  can_resume: boolean;
}

export interface Channel {
  id: string;
  name: string;
  logo: string;
  group: string;
  stream_url: string;
  headers: [string, string][];
}

export interface InstalledAddon {
  manifest_url: string;
  name?: string;
  version?: string | null;
  description?: string | null;
  enabled: boolean;
  types?: string[];
}
