// Runs for every page before it is drawn (Starlight's route middleware).
import { defineRouteMiddleware } from "@astrojs/starlight/route-data";

// The home page is a "splash" page, which Starlight draws without the menu:
// on a phone nothing led from its top to the guide (design review, Dec 2026).
// It gets the menu every other page has; theme.css shows it on phones only,
// so the wide page stays as it is.
export const onRequest = defineRouteMiddleware(({ locals }) => {
  const route = locals.starlightRoute;
  if (route.entry.data.hero && route.entry.data.template === "splash") route.hasSidebar = true;
});
