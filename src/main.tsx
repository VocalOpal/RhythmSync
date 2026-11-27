import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./styles.css";

class AppErrorBoundary extends React.Component<{ children: React.ReactNode }, { error: Error | null }> {
  state: { error: Error | null } = { error: null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  render() {
    if (this.state.error) {
      return (
        <div style={{ padding: 36, maxWidth: 640, margin: "60px auto", fontFamily: "var(--font)" }}>
          <h1 style={{ fontSize: 22, marginBottom: 8 }}>Something went wrong</h1>
          <p style={{ color: "var(--text-2)", marginBottom: 16 }}>
            RhythmSync hit an unexpected UI error. Your replays and database are safe.
          </p>
          <pre className="card mono small" style={{ whiteSpace: "pre-wrap", overflowX: "auto", color: "var(--red)" }}>
            {this.state.error.message}
          </pre>
          <button
            className="btn primary"
            style={{ marginTop: 16 }}
            onClick={() => this.setState({ error: null })}
          >
            Try again
          </button>
        </div>
      );
    }
    return this.props.children;
  }
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <AppErrorBoundary>
      <App />
    </AppErrorBoundary>
  </React.StrictMode>,
);
