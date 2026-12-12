import { useEffect, useState } from "react";
import logo from "../../assets/brand/logo.svg";
import { call } from "./api";
import { Empty, useChanged } from "./common";
import { Activity } from "./pages/Activity";
import { AddWant } from "./pages/AddWant";
import { Config } from "./pages/Config";
import { Library } from "./pages/Library";
import { TitlePage } from "./pages/TitlePage";
import { Wants } from "./pages/Wants";
import { Link, useLocation } from "./router";
import type { WantListOutput } from "./types";
import { WANT_STATE_LABEL, wantState } from "./words";

export function App() {
  const { path, query } = useLocation();
  return (
    <>
      <header className="site-header">
        <Link to="/" className="brand">
          <img src={logo} alt="" />
          Bowerbird
        </Link>
        <nav>
          <Link to="/" className={path === "/" || path.startsWith("/titles/") ? "on" : undefined}>
            Library
          </Link>
          <Link to="/wants" className={path === "/wants" ? "on" : undefined}>
            Wants
          </Link>
          <HelpBadge path={path} />
          <Link to="/activity" className={path === "/activity" ? "on" : undefined}>
            Activity
          </Link>
          <Link to="/config" className={path === "/config" ? "on" : undefined}>
            Config
          </Link>
        </nav>
        <Link to="/add" className="add-want">
          Add a Want
        </Link>
      </header>
      <main>
        <Page path={path} query={query} />
      </main>
    </>
  );
}

/** How many Wants are stuck, linking to them; nothing when none is. */
function HelpBadge({ path }: { path: string }) {
  const changed = useChanged();
  const [count, setCount] = useState(0);
  // Not useLoad: it would blank the badge while each page change rereads it.
  useEffect(() => {
    let current = true;
    call<WantListOutput>("want_list", {}).then(
      ({ wants }) => current && setCount(wants.filter((want) => wantState(want) === "stuck").length),
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [path, changed]);
  if (count === 0) return null;
  return (
    <Link to="/wants?state=stuck" className="help-badge">
      {count} {WANT_STATE_LABEL.stuck.toLowerCase()}
    </Link>
  );
}

function Page({ path, query }: { path: string; query: URLSearchParams }) {
  if (path === "/") return <Library />;
  if (path === "/wants") return <Wants state={query.get("state")} />;
  if (path === "/add") return <AddWant />;
  if (path === "/activity") return <Activity />;
  if (path === "/config") return <Config />;
  const title = /^\/titles\/(title_[0-9A-Za-z]+)$/.exec(path);
  if (title?.[1]) return <TitlePage key={title[1]} titleId={title[1]} />;
  return (
    <Empty title="No page here">
      <Link to="/">Back to the library</Link>
    </Empty>
  );
}
