import { useState } from "react";
import { call } from "../api";
import { WantActions } from "../actions";
import { Empty, ErrorBox, KindTag, Loading, StatePill, useLoad } from "../common";
import { Link } from "../router";
import type { WantListOutput, WantState } from "../types";
import { WANT_STATE_LABEL, dateLabel, scopeLabel } from "../words";

const STATES: WantState[] = ["pending", "active", "waiting", "stuck", "fulfilled", "paused", "cancelled"];

export function Wants() {
  const [state, setState] = useState<WantState | "">("");
  const [version, setVersion] = useState(0);
  const loaded = useLoad(() => call<WantListOutput>("want_list", state ? { state } : {}), [state, version]);

  return (
    <section>
      <div className="page-head">
        <h1>Wants</h1>
        {loaded.status === "ready" && <span className="count">{loaded.value.wants.length}</span>}
      </div>
      <div className="toolbar">
        <select value={state} onChange={(event) => setState(event.target.value as WantState | "")}>
          <option value="">Every state</option>
          {STATES.map((s) => (
            <option key={s} value={s}>
              {WANT_STATE_LABEL[s]}
            </option>
          ))}
        </select>
      </div>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        (loaded.value.wants.length === 0 ? (
          state ? (
            <Empty title={`No Wants are ${WANT_STATE_LABEL[state].toLowerCase()}`} />
          ) : (
            <Empty title="Nothing is wanted yet">
              <p>
                A Want asks Bowerbird to get a film or a show and keep it.{" "}
                <Link to="/add">Add a Want</Link>.
              </p>
            </Empty>
          )
        ) : (
          <table className="list">
            <thead>
              <tr>
                <th>Name</th>
                <th>State</th>
                <th>What</th>
                <th>Profile</th>
                <th>Library</th>
                <th>Added</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {loaded.value.wants.map((want) => (
                <tr key={want.id}>
                  <td>
                    <Link to={`/titles/${want.title.id}`}>{want.title.name}</Link>
                    {want.title.year != null && <span className="muted"> ({want.title.year})</span>}{" "}
                    <KindTag kind={want.title.kind} />
                  </td>
                  <td>
                    <StatePill state={want.state} label={WANT_STATE_LABEL[want.state]} />
                  </td>
                  <td>{scopeLabel(want.scope, want.title.kind)}</td>
                  <td>{want.profile_id}</td>
                  <td>{want.library_id}</td>
                  <td className="muted">{dateLabel(want.added_at)}</td>
                  <td className="row-actions">
                    <WantActions want={want} onChanged={() => setVersion((v) => v + 1)} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ))}
    </section>
  );
}
