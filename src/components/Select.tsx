import * as RSelect from "@radix-ui/react-select";
import { Icon } from "./Icon";

export type Option = { value: string; label: string; title?: string };

/** Radix can't hold an empty value, which several of ours use to mean "default". */
const EMPTY = "__empty";
const toRadix = (v: string) => (v === "" ? EMPTY : v);
const fromRadix = (v: string) => (v === EMPTY ? "" : v);

/** A dropdown that matches the rest of Hearth: Radix does the keyboard, focus
 *  and screen-reader work; App.css styles it. */
export function Select({
  value, options, onChange, ariaLabel, className, small,
}: {
  value: string;
  options: Option[];
  onChange: (value: string) => void;
  ariaLabel?: string;
  className?: string;
  /** The tighter size used in menus and the model row. */
  small?: boolean;
}) {
  return (
    <RSelect.Root value={toRadix(value)} onValueChange={(v) => onChange(fromRadix(v))}>
      <RSelect.Trigger className={`select${small ? " select--small" : ""}${className ? ` ${className}` : ""}`} aria-label={ariaLabel}>
        <span className="select__value">
          <RSelect.Value />
        </span>
        <RSelect.Icon className="select__chevron">
          <Icon name="chevron" size={14} stroke={2} />
        </RSelect.Icon>
      </RSelect.Trigger>
      <RSelect.Portal>
        <RSelect.Content className="select__content" position="popper" sideOffset={4} collisionPadding={8}>
          <RSelect.Viewport className="select__viewport">
            {options.map((o) => (
              <RSelect.Item key={o.value} value={toRadix(o.value)} className="select__item" title={o.title}>
                <RSelect.ItemText>{o.label}</RSelect.ItemText>
                <RSelect.ItemIndicator className="select__check">
                  <Icon name="check" size={14} stroke={2.2} />
                </RSelect.ItemIndicator>
              </RSelect.Item>
            ))}
          </RSelect.Viewport>
        </RSelect.Content>
      </RSelect.Portal>
    </RSelect.Root>
  );
}

/** Whether a dropdown's list is open, so a menu around it doesn't close under it. */
export const selectOpen = () => !!document.querySelector(".select__content");
