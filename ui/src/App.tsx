import logo from "../../assets/brand/logo.svg";
import { Empty } from "./common";
import { Activity } from "./pages/Activity";
import { AddWant } from "./pages/AddWant";
import { Library } from "./pages/Library";
import { TitlePage } from "./pages/TitlePage";
import { Wants } from "./pages/Wants";
import { Link, usePath } from "./router";

export function App() {
  const path = usePath();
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
          <Link to="/activity" className={path === "/activity" ? "on" : undefined}>
            Activity
          </Link>
        </nav>
        <Link to="/add" className="add-want">
          Add a Want
        </Link>
      </header>
      <main>
        <Page path={path} />
      </main>
    </>
  );
}

function Page({ path }: { path: string }) {
  if (path === "/") return <Library />;
  if (path === "/wants") return <Wants />;
  if (path === "/add") return <AddWant />;
  if (path === "/activity") return <Activity />;
  const title = /^\/titles\/(\d+)$/.exec(path);
  if (title?.[1]) return <TitlePage key={title[1]} titleId={Number(title[1])} />;
  return (
    <Empty title="No page here">
      <Link to="/">Back to the library</Link>
    </Empty>
  );
}
