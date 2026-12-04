import { handleApi, type ApiContext, type ApiEnv } from "./app";

// Cloudflare Worker entry: zero-dependency Fetch handler shared with the Vite dev server.
export default {
  fetch(request: Request, env: ApiEnv, ctx: ApiContext): Promise<Response> {
    return handleApi(request, ctx, env);
  },
};
