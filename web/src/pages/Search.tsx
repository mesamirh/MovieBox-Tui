import { useEffect, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { api, providerLabel } from "../api";
import type { CatalogItem, ProviderInfo } from "../types";
import { CatalogCard, Empty, ErrorBanner, Loading, Pagination } from "../components";

export default function Search() {
  const [params, setParams] = useSearchParams();
  const initialQ = params.get("q") || "";
  const [q, setQ] = useState(initialQ);
  const [providers, setProviders] = useState<ProviderInfo[]>([]);
  const [provider, setProvider] = useState(params.get("provider") || "");
  const [items, setItems] = useState<CatalogItem[]>([]);
  const [suggestions, setSuggestions] = useState<string[]>([]);
  const [suggestOpen, setSuggestOpen] = useState(false);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const page = Number(params.get("page") || 1);

  useEffect(() => {
    void api<{ items: ProviderInfo[]; active: string }>("/api/providers")
      .then((r) => {
        const available = r.items.filter((x) => x.enabled && x.available);
        setProviders(available);
        setProvider((current) => current || params.get("provider") || r.active || available[0]?.id || "");
      })
      .catch((e) => setError(e instanceof Error ? e.message : "Could not load providers"));
  }, [params]);

  useEffect(() => {
    const value = q.trim();
    if (!value || !suggestOpen) {
      setSuggestions([]);
      return;
    }
    const id = window.setTimeout(() => {
      void api<{ items: string[] }>(`/api/suggest?q=${encodeURIComponent(value)}`)
        .then((r) => setSuggestions(r.items))
        .catch(() => setSuggestions([]));
    }, 300);
    return () => window.clearTimeout(id);
  }, [q, suggestOpen]);

  useEffect(() => {
    const search = params.get("q");
    if (!search || !provider) {
      setItems([]);
      return;
    }
    setLoading(true);
    setError("");
    void api<{ items: CatalogItem[] }>(`/api/search?provider=${encodeURIComponent(provider)}&q=${encodeURIComponent(search)}&page=${page}`)
      .then((r) => setItems(r.items))
      .catch((e) => setError(e instanceof Error ? e.message : "Search failed"))
      .finally(() => setLoading(false));
  }, [params, provider, page]);

  const submit = (event: React.FormEvent) => {
    event.preventDefault();
    const next = new URLSearchParams(params);
    if (q.trim()) next.set("q", q.trim());
    else next.delete("q");
    if (provider) next.set("provider", provider);
    next.set("page", "1");
    setParams(next);
    setSuggestions([]);
    setSuggestOpen(false);
  };

  const pickSuggestion = (s: string) => {
    setQ(s);
    setSuggestOpen(false);
    setSuggestions([]);
    const next = new URLSearchParams(params);
    next.set("q", s);
    next.set("page", "1");
    if (provider) next.set("provider", provider);
    setParams(next);
  };

  const goPage = (nextPage: number) => {
    const next = new URLSearchParams(params);
    next.set("page", String(nextPage));
    setParams(next);
  };

  return (
    <section>
      <div className="page-heading">
        <div>
          <p className="eyebrow">Find something to watch</p>
          <h1>Search</h1>
        </div>
      </div>
      <form className="searchbar" onSubmit={submit}>
        <div className="suggest-wrap">
          <input
            type="search"
            aria-label="Search titles"
            value={q}
            onChange={(e) => {
              setQ(e.target.value);
              setSuggestOpen(true);
            }}
            onBlur={() => setSuggestOpen(false)}
            placeholder="Search titles…"
          />
          {suggestOpen && suggestions.length > 0 && (
            <div className="suggestions">
              {suggestions.map((s) => (
                <button type="button" key={s} onMouseDown={(e) => e.preventDefault()} onClick={() => pickSuggestion(s)}>
                  {s}
                </button>
              ))}
            </div>
          )}
        </div>
        <select value={provider} onChange={(e) => setProvider(e.target.value)}>
          <option value="">Provider</option>
          {providers.map((p) => (
            <option key={p.id} value={p.id}>
              {p.label || providerLabel(p.id)}
            </option>
          ))}
        </select>
        <button className="button primary">Search</button>
      </form>
      {error && <ErrorBanner message={error} />}
      {!params.get("q") ? (
        <Empty>Enter a title to search.</Empty>
      ) : loading ? (
        <Loading />
      ) : items.length ? (
        <>
          <div className="poster-grid">
            {items.map((item) => (
              <CatalogCard key={`${item.id.provider}:${item.id.value}`} item={item} />
            ))}
          </div>
          <Pagination page={page} onPage={goPage} />
        </>
      ) : (
        <Empty>No results for “{params.get("q")}”.</Empty>
      )}
    </section>
  );
}
