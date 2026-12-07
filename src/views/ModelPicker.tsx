import {
  Combobox,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
} from "@/components/ui/combobox";

/** Cloud catalogs hold hundreds of models, so the picker filters as you type. */
export default function ModelPicker({
  id,
  models,
  value,
  placeholder,
  disabled,
  onChange,
}: {
  id: string;
  models: string[];
  value: string;
  placeholder: string;
  disabled: boolean;
  onChange: (model: string) => void;
}) {
  return (
    <Combobox
      items={models}
      value={value || null}
      disabled={disabled}
      autoHighlight
      onValueChange={(next) => {
        if (next) onChange(next);
      }}
    >
      <ComboboxInput id={id} className="w-full min-w-0" spellCheck={false} placeholder={placeholder} />
      <ComboboxContent>
        <ComboboxEmpty>Моделі не знайдено.</ComboboxEmpty>
        <ComboboxList>
          {(model: string) => (
            <ComboboxItem key={model} value={model}>
              {model}
            </ComboboxItem>
          )}
        </ComboboxList>
      </ComboboxContent>
    </Combobox>
  );
}
