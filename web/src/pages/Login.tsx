import { useState } from "react";
import { api, ApiError } from "../api";

export default function Login({ onLogin }: { onLogin: () => void }) {
  const [password, setPassword] = useState(""); const [error, setError] = useState(""); const [busy, setBusy] = useState(false);
  const submit = async (event: React.FormEvent) => { event.preventDefault(); setBusy(true); setError(""); try { await api("/api/auth/login", { method: "POST", body: JSON.stringify({ password }) }); onLogin(); } catch (err) { setError(err instanceof ApiError ? err.message : "Unable to sign in"); } finally { setBusy(false); } };
  return <div className="login-screen"><form className="login-card" onSubmit={(e) => void submit(e)}><div className="brand">MovieBox</div><h1>Welcome back</h1><p className="muted">Sign in to your self-hosted library.</p><label>Password<input autoFocus type="password" value={password} onChange={(e) => setPassword(e.target.value)} /></label>{error && <div className="inline-error">{error}</div>}<button className="button primary wide" disabled={busy}>{busy ? "Signing in…" : "Sign in"}</button></form></div>;
}
