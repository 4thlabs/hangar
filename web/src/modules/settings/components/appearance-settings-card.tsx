import { ChevronDownIcon } from "lucide-react";
import { colorModes, isColorMode, isThemePalette, themePalettes } from "#libs/preferences";
import { usePreferences, useSetPreferences } from "#modules/common/hooks/use-preferences.ts";
import { Button } from "#modules/common/ui/button.tsx";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "#modules/common/ui/card.tsx";
import { DropdownMenuRadioGroup, DropdownMenuRadioItem } from "#modules/common/ui/dropdown-menu-radio.tsx";
import { DropdownMenu, DropdownMenuContent, DropdownMenuTrigger } from "#modules/common/ui/dropdown-menu.tsx";
import { Field, FieldContent, FieldDescription, FieldGroup, FieldLabel } from "#modules/common/ui/field.tsx";
import { settingsLabels } from "#modules/settings/helpers/settings-labels.ts";
import { m } from "#paraglide/messages.js";

type PreferenceFieldProps<T extends string> = {
  id: string;
  label: string;
  description: string;
  value: T;
  options: readonly { value: T; label: string }[];
  onValueChange: (value: unknown) => void;
};

/** A preference picked from a menu, which shows the one picked. */
function PreferenceField<T extends string>({
  id,
  label,
  description,
  value,
  options,
  onValueChange,
}: PreferenceFieldProps<T>) {
  const valueLabel = options.find(option => option.value === value)?.label ?? value;

  return (
    <Field orientation="responsive">
      <FieldContent>
        <FieldLabel id={`${id}-label`} htmlFor={id}>
          {label}
        </FieldLabel>
        <FieldDescription>{description}</FieldDescription>
      </FieldContent>
      <DropdownMenu>
        <DropdownMenuTrigger render={<Button id={id} variant="outline" className="min-w-40 justify-between" />}>
          {valueLabel}
          <ChevronDownIcon data-icon="inline-end" />
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="min-w-40">
          <DropdownMenuRadioGroup value={value} onValueChange={onValueChange}>
            {options.map(option => (
              <DropdownMenuRadioItem key={option.value} value={option.value}>
                {option.label}
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
        </DropdownMenuContent>
      </DropdownMenu>
    </Field>
  );
}

/** The look of the site: its palette and its color mode, remembered in cookies, applied at once. */
export function AppearanceSettingsCard() {
  const { themePalette, theme } = usePreferences();
  const setPreferences = useSetPreferences();
  const modes = colorModes.map(value => ({ value, label: settingsLabels.colorModes[value]() }));

  function handlePaletteChange(value: unknown) {
    if (typeof value === "string" && isThemePalette(value)) {
      setPreferences({ themePalette: value });
    }
  }

  function handleModeChange(value: unknown) {
    if (typeof value === "string" && isColorMode(value)) {
      setPreferences({ theme: value });
    }
  }

  return (
    <Card className="w-full max-w-2xl">
      <CardHeader>
        <CardTitle>{m.settings_appearance_title()}</CardTitle>
        <CardDescription>{m.settings_appearance_description()}</CardDescription>
      </CardHeader>
      <CardContent>
        <FieldGroup>
          <PreferenceField
            id="theme-palette"
            label={m.settings_appearance_palette()}
            description={m.settings_appearance_palette_description()}
            value={themePalette}
            options={themePalettes}
            onValueChange={handlePaletteChange}
          />
          <PreferenceField
            id="color-mode"
            label={m.settings_appearance_mode()}
            description={m.settings_appearance_mode_description()}
            value={theme}
            options={modes}
            onValueChange={handleModeChange}
          />
        </FieldGroup>
      </CardContent>
    </Card>
  );
}
