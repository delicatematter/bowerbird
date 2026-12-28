import { useState } from "react";

/** A stored Secret's field holds this, never the Secret or its length. */
export const SECRET_MASK = "••••••••";

/**
 * The one input for a Secret. Nothing stored: empty. Stored: the mask, which a click empties and a blur
 * with nothing typed brings back. The mask is display only, so a save that never saw a typed value sends
 * no change. Backspace or Delete in the emptied field reports an empty value: where a Secret can be
 * removed, that removes it.
 */
export function SecretBox(props: {
  label: string;
  stored: boolean;
  typed: string;
  onType: (text: string) => void;
  disabled?: boolean;
  refused?: boolean;
  describedBy?: string;
}) {
  const [focused, setFocused] = useState(false);
  const masked = props.stored && props.typed === "" && !focused;
  return (
    <input
      type="password"
      autoComplete="new-password"
      spellCheck={false}
      aria-label={props.label}
      aria-describedby={props.describedBy}
      value={masked ? SECRET_MASK : props.typed}
      disabled={props.disabled}
      aria-invalid={props.refused || undefined}
      onFocus={() => setFocused(true)}
      onBlur={() => setFocused(false)}
      onChange={(event) => props.onType(event.target.value)}
      onKeyDown={(event) => {
        if (props.stored && props.typed === "" && (event.key === "Backspace" || event.key === "Delete")) props.onType("");
      }}
    />
  );
}
