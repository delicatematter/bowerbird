// The Address column every list of connections shares.
import { Fragment } from "react";

/** An address wraps only before a dot and after a slash or colon, never inside a word. */
export function AddressCell({ url }: { url: string }) {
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
    </td>
  );
}
