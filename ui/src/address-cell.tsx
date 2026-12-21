// The Address column every list of connections shares.

export function AddressCell({ url }: { url: string }) {
  return (
    <td data-label="Address">
      <code className="connection-address">{url}</code>
    </td>
  );
}
