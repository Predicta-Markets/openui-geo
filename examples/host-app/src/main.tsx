import { createRoot } from "react-dom/client";
import { App } from "./App";
import { QaPage } from "./qa";

// `?qa` opens the OUG-11 loading and error views; everything else is the canned-answer chat page.
const isQa = new URLSearchParams(location.search).has("qa");
createRoot(document.getElementById("root")!).render(isQa ? <QaPage /> : <App />);
