// One stored connection of a list on Settings: its name, its address, and Connect beside Edit and its bin.
import type { ReactNode } from "react";
import { AddressCell } from "./address-cell";
import { ConnectButton } from "./connect-button";
import { Help } from "./help";
import { TableRow } from "./table-row";

export function ConnectionRow(props: {
  id: string;
  name: string;
  url: string;
  /** Why it is pinned: it has no Edit and no bin then. */
  pinned?: string;
  connect: Pick<Parameters<typeof ConnectButton>[0], "connect" | "known">;
  onEdit: () => void;
  bin: ReactNode;
}) {
  const { name, pinned } = props;
  return (
    <TableRow rowStyle="plain" data-connection={props.id} opens={pinned ? undefined : props.onEdit}>
      <td className="row-name">{name}</td>
      <AddressCell url={props.url} />
      <td className="row-actions">
        <ConnectButton name={name} {...props.connect}>
          {pinned ? (
            <span>
              Pinned <Help text={pinned} about={`${name} pinned`} />
            </span>
          ) : (
            <>
              <button type="button" aria-label={`Edit ${name}`} onClick={props.onEdit}>
                Edit
              </button>
              {props.bin}
            </>
          )}
        </ConnectButton>
      </td>
    </TableRow>
  );
}
