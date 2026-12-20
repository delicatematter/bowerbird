// The columns every list of connections shares: `Secrets` right after Name, each stored Secret's name one per line, and `Address`.
import type { Loaded } from "./common";
import type { SecretListOutput, SecretUse } from "./types";

/** The names of the Secrets with a value that `owns` finds a use of. */
export const secretsOf = (list: SecretListOutput, owns: (use: SecretUse) => boolean): string[] =>
  list.secrets.filter((secret) => secret.set && secret.used_by.some(owns)).map((secret) => secret.name);

/** The Secrets a Config item of `kind` named `id` names; none while the list loads. */
export const itemSecrets = (list: Loaded<SecretListOutput>, kind: string, id: string) =>
  list.status === "ready" ? secretsOf(list.value, (use) => use.by === kind && use.id === id) : [];

export function SecretsCell({ names }: { names: string[] }) {
  return (
    <td data-label="Secrets">
      {names.map((name) => (
        <div key={name}>
          <code>{name}</code>
        </div>
      ))}
    </td>
  );
}

export function AddressCell({ url }: { url: string }) {
  return (
    <td data-label="Address">
      <code className="connection-address">{url}</code>
    </td>
  );
}
