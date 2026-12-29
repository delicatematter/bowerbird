// The Address column every list of connections shares.
import { Fragment } from "react";
import { LockedWhy } from "./fields";

/** An address wraps only before a dot and after a slash or colon, never inside a word. */
export function AddressCell({ url, why }: { url: string; /** Why it cannot be changed. */ why?: string }) {
  const pieces = url.split(/(?=\.)|(?<=[/:])/);
  return (
    <td data-label="Address">
      <code className="connection-address">
        {pieces.map((piece, at) => (
          <Fragment key={at}>
            {at > 0 && <wbr />}
            {piece}
          </Fragment>
        ))}
      </code>
      {why && (
        <div>
          <LockedWhy>{why}</LockedWhy>
        </div>
      )}
    </td>
  );
}
