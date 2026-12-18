import { Keyboard, Monitor, Moon, Palette, Repeat, Sun } from "lucide-react";
import {
  Item,
  ItemActions,
  ItemContent,
  ItemDescription,
  ItemGroup,
  ItemMedia,
  ItemTitle,
} from "@/components/ui/item";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import type { AppSettings } from "@/bindings";
import { defaultSettings } from "@/api/capture-api";
import ShortcutControl from "@/views/ShortcutControl";

export default function SettingsView({
  settings,
  onChange,
}: {
  settings: AppSettings;
  onChange: (settings: AppSettings) => void;
}) {
  return (
    <div className="flex flex-col gap-8">
      <section className="flex flex-col gap-3" aria-labelledby="settings-appearance">
        <h2 id="settings-appearance" className="text-sm font-semibold">Вигляд</h2>
        <ItemGroup>
          <Item variant="outline">
            <ItemMedia variant="icon">
              <Palette aria-hidden="true" />
            </ItemMedia>
            <ItemContent>
              <ItemTitle>Тема</ItemTitle>
              <ItemDescription>Світла, темна або як у системі.</ItemDescription>
            </ItemContent>
            <ItemActions>
              <ToggleGroup
                aria-label="Тема інтерфейсу"
                variant="outline"
                size="sm"
                value={[settings.theme]}
                onValueChange={(values) => {
                  const next = values[0];
                  if (next === "system" || next === "light" || next === "dark") {
                    onChange({ ...settings, theme: next });
                  }
                }}
              >
                <ToggleGroupItem value="system">
                  <Monitor data-icon="inline-start" aria-hidden="true" />
                  Система
                </ToggleGroupItem>
                <ToggleGroupItem value="light">
                  <Sun data-icon="inline-start" aria-hidden="true" />
                  Світла
                </ToggleGroupItem>
                <ToggleGroupItem value="dark">
                  <Moon data-icon="inline-start" aria-hidden="true" />
                  Темна
                </ToggleGroupItem>
              </ToggleGroup>
            </ItemActions>
          </Item>
        </ItemGroup>
      </section>

      <section className="flex flex-col gap-3" aria-labelledby="settings-capture">
        <h2 id="settings-capture" className="text-sm font-semibold">Захоплення</h2>
        <ItemGroup>
          <Item variant="outline">
            <ItemMedia variant="icon">
              <Keyboard aria-hidden="true" />
            </ItemMedia>
            <ItemContent>
              <ItemTitle>Гаряча клавіша</ItemTitle>
              <ItemDescription>Запускає виділення фрагмента екрана.</ItemDescription>
            </ItemContent>
            <ItemActions>
              <ShortcutControl
                value={settings.shortcut}
                defaultShortcut={defaultSettings.shortcut}
                onChange={(shortcut) => onChange({ ...settings, shortcut })}
              />
            </ItemActions>
          </Item>
          <Item variant="outline">
            <ItemMedia variant="icon">
              <Repeat aria-hidden="true" />
            </ItemMedia>
            <ItemContent>
              <ItemTitle>Повтор області</ItemTitle>
              <ItemDescription>Перекладає останню виділену область без нового виділення.</ItemDescription>
            </ItemContent>
            <ItemActions>
              <ShortcutControl
                value={settings.repeatShortcut}
                defaultShortcut={defaultSettings.repeatShortcut}
                onChange={(repeatShortcut) => onChange({ ...settings, repeatShortcut })}
              />
            </ItemActions>
          </Item>
        </ItemGroup>
      </section>
    </div>
  );
}
