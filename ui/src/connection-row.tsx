// One stored connection of a list on Settings: its name, its address, and Connect beside Edit and its bin.
import type { ReactNode } from "react";
import { AddressCell } from "./address-cell";
import { ConnectButton } from "./connect-button";
import { TableRow } from "./table-row";

export function ConnectionRow(props: {
  id: string;
  name: string;
  url: string;
  connect: Pick<Parameters<typeof ConnectButton>[0], "connect" | "known">;
  onEdit: () => void;
  bin: ReactNode;
}) {
  const { name } = props;
  return (
    <TableRow rowStyle="plain" data-connection={props.id} opens={props.onEdit}>
      <td className="row-name">{name}</td>
      <AddressCell url={props.url} />
      <td className="row-actions">
        <ConnectButton name={name} {...props.connect}>
          <button type="button" aria-label={`Edit ${name}`} onClick={props.onEdit}>
            Edit
          </button>
          {props.bin}
        </ConnectButton>
      </td>
    </TableRow>
  );
}
