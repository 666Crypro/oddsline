import { Buffer } from "buffer";
(globalThis as unknown as { Buffer: typeof Buffer }).Buffer = Buffer;
import React from "react";
import ReactDOM from "react-dom/client";
import * as WA from "@solana/wallet-adapter-react";
import * as WUI from "@solana/wallet-adapter-react-ui";
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const { ConnectionProvider, WalletProvider } = WA as any;
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const { WalletModalProvider } = WUI as any;
import "@solana/wallet-adapter-react-ui/styles.css";
import "./style.css";
import App from "./App";

// Public devnet RPC by default; pass ?rpc=https://your-devnet-endpoint to use your own.
const RPC = new URLSearchParams(window.location.search).get("rpc") ?? (import.meta.env.VITE_RPC_URL as string | undefined) ?? "https://api.devnet.solana.com";

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ConnectionProvider endpoint={RPC}>
      <WalletProvider wallets={[]} autoConnect>
        <WalletModalProvider>
          <App />
        </WalletModalProvider>
      </WalletProvider>
    </ConnectionProvider>
  </React.StrictMode>,
);
