import { useState } from "react";
import { flushSync } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import { tools } from "../tools/registry";
import HomeScreen from "./HomeScreen";
import ToolPage from "./ToolPage";

/**
 * Root shell of the app: a tiny state-based view switch between the home
 * screen and one open tool. No router needed at this size.
 */
export default function App() {
  const [activeToolId, setActiveToolId] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [failure, setFailure] = useState<"enter" | "exit" | null>(null);

  async function changeProtection(enabled: boolean) {
    if (pending) return;
    flushSync(() => {
      setPending(true);
      setFailure(null);
      if (!enabled) setActiveToolId(null);
    });
    try {
      if (!enabled) {
        // Give WebView a frame to paint Home after unmounting Vault.
        await new Promise<void>((resolve) =>
          requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
        );
      }
      await invoke("vault_set_capture_protection", { enabled });
      if (enabled) setActiveToolId("vault");
    } catch {
      setFailure(enabled ? "enter" : "exit");
    } finally {
      setPending(false);
    }
  }

  const activeTool =
    activeToolId === null
      ? null
      : (tools.find((tool) => tool.id === activeToolId) ?? null);

  if (activeTool === null) {
    return (
      <HomeScreen
        pending={pending}
        failure={failure}
        onRetry={() => void changeProtection(false)}
        onOpenTool={(id) => {
          if (id === "vault") void changeProtection(true);
          else setActiveToolId(id);
        }}
      />
    );
  }

  return (
    <ToolPage
      tool={activeTool}
      onBack={() => {
        if (activeTool.id === "vault") void changeProtection(false);
        else setActiveToolId(null);
      }}
    />
  );
}
