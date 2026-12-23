import { BrowserRouter, NavLink, Navigate, Route, Routes } from "react-router-dom";
import Home from "./pages/Home";
import Search from "./pages/Search";
import Details from "./pages/Details";
import Player from "./pages/Player";
import Downloads from "./pages/Downloads";
import LiveTv from "./pages/LiveTv";
import Addons from "./pages/Addons";
import Library from "./pages/Library";
import Settings from "./pages/Settings";

function Shell() {
  const links = [["Home", "/"], ["Search", "/search"], ["Downloads", "/downloads"], ["Live TV", "/tv"], ["Addons", "/addons"], ["Library", "/library"], ["Settings", "/settings"]];
  return <div className="app-shell"><header className="topbar"><NavLink className="brand" to="/">MovieBox</NavLink><nav>{links.map(([label, path]) => <NavLink key={path} to={path} end={path === "/"}>{label}</NavLink>)}</nav></header><main className="page"><Routes><Route path="/" element={<Home />} /><Route path="/search" element={<Search />} /><Route path="/details/:provider/:id" element={<Details />} /><Route path="/play" element={<Player />} /><Route path="/downloads" element={<Downloads />} /><Route path="/tv" element={<LiveTv />} /><Route path="/addons" element={<Addons />} /><Route path="/library" element={<Library />} /><Route path="/settings" element={<Settings />} /><Route path="*" element={<Navigate to="/" replace />} /></Routes></main></div>;
}

export default function App() {
  return <BrowserRouter><Shell /></BrowserRouter>;
}
