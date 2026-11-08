#include <SDL3/SDL.h>
#include <stdio.h>
#include <stdlib.h>

int main(void) {
    SDL_SetHint(SDL_HINT_FRAMEBUFFER_ACCELERATION, "0");
    if (!SDL_Init(SDL_INIT_VIDEO)) { fprintf(stderr, "%s\n", SDL_GetError()); return 1; }
    SDL_WindowFlags flags = SDL_WINDOW_RESIZABLE;
    if (!getenv("DIDI_PROBE_LOW_DPI")) flags |= SDL_WINDOW_HIGH_PIXEL_DENSITY;
    SDL_Window *window = SDL_CreateWindow("didi · SDL3 software framebuffer probe", 900, 500, flags);
    if (!window) { fprintf(stderr, "%s\n", SDL_GetError()); return 1; }
    Uint64 end = SDL_GetTicks() + 30000;
    bool redraw = true;
    while (SDL_GetTicks() < end) {
        if (redraw) {
            SDL_Surface *surface = SDL_GetWindowSurface(window);
            if (!surface) { fprintf(stderr, "%s\n", SDL_GetError()); return 1; }
            SDL_FillSurfaceRect(surface, NULL, SDL_MapSurfaceRGB(surface, 241, 241, 241));
            if (!SDL_UpdateWindowSurface(window)) { fprintf(stderr, "%s\n", SDL_GetError()); return 1; }
            redraw = false;
        }
        SDL_Event event;
        if (SDL_WaitEventTimeout(&event, 100)) {
            if (event.type == SDL_EVENT_QUIT) break;
            if (event.type == SDL_EVENT_WINDOW_EXPOSED || event.type == SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED) redraw = true;
        }
    }
    SDL_DestroyWindow(window);
    SDL_Quit();
    return 0;
}
