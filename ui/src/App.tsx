import { useEffect, useState } from "react";
import { call, listOperations, type OperationSpec } from "./api";

type SystemInfo = { name: string; version: string };

export function App() {
  const [info, setInfo] = useState<SystemInfo>();
  const [operations, setOperations] = useState<OperationSpec[]>([]);
  const [error, setError] = useState<string>();

  useEffect(() => {
    Promise.all([call<SystemInfo>("system_info"), listOperations()])
      .then(([info, operations]) => {
        setInfo(info);
        setOperations(operations);
      })
      .catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)));
  }, []);

  return (
    <main>
      <h1>Bowerbird</h1>
      {error && <p className="error">{error}</p>}
      {info && (
        <p>
          {info.name} {info.version}
        </p>
      )}
      <h2>Operations</h2>
      <dl>
        {operations.map((op) => (
          <div key={op.name}>
            <dt>
              <code>{op.name}</code>
              {op.read_only && <span className="tag">read-only</span>}
            </dt>
            <dd>{op.description}</dd>
          </div>
        ))}
      </dl>
    </main>
  );
}
