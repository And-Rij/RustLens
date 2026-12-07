import { Cpu, History, ScanText, Settings, type LucideIcon } from "lucide-react";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarTrigger,
} from "@/components/ui/sidebar";

export type Screen = "translate" | "history" | "models" | "settings";

export const screenLabels: Record<Screen, string> = {
  translate: "Переклад",
  history: "Історія",
  models: "Моделі",
  settings: "Налаштування",
};

type NavItem = { screen: Screen; icon: LucideIcon };

const mainItems: NavItem[] = [
  { screen: "translate", icon: ScanText },
  { screen: "history", icon: History },
  { screen: "models", icon: Cpu },
];

const footerItems: NavItem[] = [{ screen: "settings", icon: Settings }];

export default function AppSidebar({
  screen,
  onScreenChange,
}: {
  screen: Screen;
  onScreenChange: (screen: Screen) => void;
}) {
  function menu(items: NavItem[]) {
    return (
      <SidebarMenu>
        {items.map(({ screen: target, icon: Icon }) => (
          <SidebarMenuItem key={target}>
            <SidebarMenuButton
              tooltip={screenLabels[target]}
              isActive={screen === target}
              aria-current={screen === target ? "page" : undefined}
              onClick={() => onScreenChange(target)}
            >
              <Icon aria-hidden="true" />
              <span>{screenLabels[target]}</span>
            </SidebarMenuButton>
          </SidebarMenuItem>
        ))}
      </SidebarMenu>
    );
  }

  return (
    <Sidebar collapsible="icon">
      <SidebarHeader>
        <SidebarTrigger aria-label="Показати або сховати підписи меню" />
      </SidebarHeader>
      <SidebarContent>
        <SidebarGroup>{menu(mainItems)}</SidebarGroup>
      </SidebarContent>
      <SidebarFooter>{menu(footerItems)}</SidebarFooter>
    </Sidebar>
  );
}
