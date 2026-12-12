import { useEffect, useState } from "react";
import logo from "../../assets/brand/logo.svg";
import { call } from "./api";
import { Empty, useChanged } from "./common";
import { Activity } from "./pages/Activity";
import { AddWant } from "./pages/AddWant";
import { Config } from "./pages/Config";
import { Library } from "./pages/Library";
import { Profiles } from "./pages/Profiles";
import { TitlePage } from "./pages/TitlePage";
import { WantPage } from "./pages/WantPage";
import { Wants } from "./pages/Wants";
import { Warnings } from "./pages/Warnings";
import { Link, useLocation } from "./router";
import type { WarningListOutput } from "./types";

export function App() {
  const { path } = useLocation();
  const on = (prefix: string) => (path === prefix || path.startsWith(`${prefix}/`) ? "on" : undefined);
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
          <Link to="/wants" className={on("/wants")}>
            Wants
          </Link>
          <Link to="/profiles" className={on("/profiles")}>
            Profiles
          </Link>
          <Link to="/activity" className={on("/activity")}>
            Activity
          </Link>
          <Link to="/config" className={path === "/config" ? "on" : undefined}>
            Config
          </Link>
          <WarningBadge path={path} />
        </nav>
        <Link to="/add" className="add-want">
          Add
        </Link>
      </header>
      <main>
        <Page path={path} />
      </main>
    </>
  );
}

/** How many Warnings wait for an answer, linking to them; nothing when none does. */
function WarningBadge({ path }: { path: string }) {
  const changed = useChanged();
  const [count, setCount] = useState(0);
  // Not useLoad: it would blank the badge while each page change rereads it.
  useEffect(() => {
    let current = true;
    call<WarningListOutput>("warning_list", {}).then(
      ({ warnings }) => current && setCount(warnings.length),
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [path, changed]);
  if (count === 0) return null;
  return (
    <Link to="/warnings" className={path === "/warnings" ? "help-badge on" : "help-badge"}>
      {count} {count === 1 ? "warning" : "warnings"}
    </Link>
  );
}

function Page({ path }: { path: string }) {
  if (path === "/") return <Library />;
  if (path === "/wants") return <Wants />;
  if (path === "/add") return <AddWant />;
  if (path === "/activity") return <Activity />;
  if (path === "/config") return <Config />;
  if (path === "/profiles") return <Profiles />;
  if (path === "/warnings") return <Warnings />;
  const title = /^\/titles\/(title_[0-9A-Za-z]+)$/.exec(path);
  if (title?.[1]) return <TitlePage key={title[1]} titleId={title[1]} />;
  const want = /^\/wants\/(want_[0-9A-Za-z]+)$/.exec(path);
  if (want?.[1]) return <WantPage key={want[1]} wantId={want[1]} />;
  return (
    <Empty title="No page here">
      <Link to="/">Back to the library</Link>
    </Empty>
  );
}
