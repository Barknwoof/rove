# Provider and metadata feasibility

Checked 2026-12-29; streaming providers checked again 2027-01-02. **[P]** read at the primary source. **[S]** read through web search extracts of the provider's own pages, because this environment could not open those pages directly. **[C]** community report or third-party summary. Re-read the live terms before building any provider marked [S] or [C]. This is not legal advice.

## Verdicts

| Provider | Official API | Full playback in Rove | Verdict |
|---|---|---|---|
| Navidrome / OpenSubsonic | Yes, open | Yes | **Core. Phase 3** |
| Local files | n/a | Yes | **Core. Phase 2** |
| Jellyfin | Yes, open source server | Yes | **Best second provider. Phase 6.** Use only the sign-in methods left in 12.0 (September 2026), which turned the legacy ones off |
| Plex | Yes, documented | Likely; terms not read | Only if asked for. Read the terms first |
| Apple Music | Yes | iOS and macOS through MusicKit. Android SDK reported to play newer songs silently. Windows and Linux only through the web beta in a browser view, which Apple has not confirmed as allowed | After Jellyfin, with the iOS app. Needs the paid Apple developer membership (99 USD a year) |
| Spotify | Yes, tightly limited | Only through Spotify's own SDK, app or Soloist player | No integration. Plain links, or import of a playlist file the user exported |
| TIDAL | Yes | Official Player module, 30 s previews | No. Full playback is not open to other apps |
| YouTube Music | No official music API found | Policy bars audio-only, background and cached playback through the API | Not in core. Unofficial route would be an isolated experiment |
| Deezer | Yes, closed to new apps | No | No. The public API was reported as closing in January 2027; on 2026-12-29 Deezer said the timeline was under review [C] |
| JioSaavn | Private; policy grants the public no access | No | Not feasible without a partnership |
| SoundCloud | Yes, needs Artist Pro (99 USD a year) | Yes, 1,500 plays a day per app | No. Terms bar playback that combines it with other services |
| Qobuz | No open sign-up found | No | No. Official developer page could not be read |
| Amazon Music | Closed beta for approved developers | No | No |
| Jamendo | Yes, free for non-commercial apps | Yes, no offline access | Possible extra, low value |

**Decided 2027-01-02 by the project owner:** Navidrome, then Jellyfin, then Apple Music with the iOS app. YouTube Music and Spotify are skipped for now, links included.

No streaming provider belongs in the first release. None may bypass DRM or use another app's client identity, which rules out copying the approach in Sonora's Spotify, Deezer, Tidal and Apple crates.

## The ten questions, per streaming provider

| | Spotify | Apple Music | YouTube Music | JioSaavn | Deezer | TIDAL |
|---|---|---|---|---|---|---|
| 1 Official API | Web API [S] | Apple Music API, MusicKit [S] | YouTube Data API only; none found for Music [S] | Private and restricted [S] | Yes, availability uncertain [C] | Yes [S] |
| 2 Authentication | User token | Signed developer token (ES256, 6 months at most) plus user token [S] | Google account | Credentials issued by JioSaavn [S] | OAuth | OAuth 2.0 [C] |
| 3 OAuth | Yes, PKCE for apps with no server secret | No, Apple's own token flow | Yes | n/a | Yes | Code with PKCE [C] |
| 4 Playback API | SDKs only (web, iOS, Android remote) | MusicKit; Android media playback library [S] | Embedded player only | None public | Not confirmed | Official Player module only [S] |
| 5 Subscription | Listener needs Premium; developer needs Premium in development mode [S] | Apple Music subscription | Varies | n/a | n/a, closed to new apps | Subscription |
| 6 Platform limits | Web, iOS and Android SDKs; Soloist on Linux, Mac and Windows, one key per user | No native Windows or Linux SDK found | Player must be visible [S] | n/a | Not confirmed | Web, iOS, Android [C] |
| 7 DRM | Protected; no raw audio, so no Rove engine, EQ or gapless | Protected; same limit | Same limit | n/a | Protected | Protected |
| 8 Commercial use | Not allowed for streaming apps; mixing with other services' content barred [S] | Check the programme licence | See API terms | Barred | Not confirmed | Non-commercial only [S] |
| 9 Rate limits | Personal tier: the owner plus 5 users, shared account quota. Business tier: all users, registered businesses only, since 2026-12-08 [P] | Not found | Daily quota units | n/a | Not confirmed | Not found |
| 10 Feasible | No, links only | iOS and macOS, later | No, experiment at most | No | No | No, links only |

Two consequences for the design:
- **Protected providers never pass through Rove's engine.** The provider contract needs a second playback kind, "handoff", where another player owns the audio.
- **Spotify's policy bars integrating its streams with content from another service, lyrics included** [S]. A mixed queue of Navidrome and Spotify tracks would conflict with it. Spotify staff say the rule covers the app as a whole, so a separate Spotify mode does not avoid it.
- **Soloist does not change this.** Each user needs their own key and apps may not redistribute it.
- **Apple Music keeps its own queue.** Its licence bars synchronizing its music with other content, and the current wording still has to be read in full.
- **App Review guideline 5.2.2** lets Apple ask for proof that each service permits the app. One unofficial integration could block the whole app.

## OpenSubsonic, primary sources

Navidrome's `master` on 2026-12-26 advertises these extensions [P, `server/subsonic/opensubsonic.go`]: `transcodeOffset` 1, `formPost` 1, `songLyrics` 1 and 2, `indexBasedQueue` 1, `transcoding` 1, `playbackReport` 1, `topSongsByArtistId` 1, `apiKeyAuthentication` 1, and `sonicSimilarity` 1 when a provider plugin is installed. The minimum released version for each was not checked, which is why Rove must ask the server and never infer from a version string.
The specification also defines `getPodcastEpisode` [P, `opensubsonic/open-subsonic-api`].

`sonicSimilarity` matters to Rove: where the server offers it, audio-based similarity needs no analysis on the device.

## Metadata services

| Service | Key | Limits and terms | Use in Rove | Default |
|---|---|---|---|---|
| MusicBrainz | None; needs an identifying User-Agent | 1 request per second per client application; 503 beyond it, IP blocks possible [S] | IDs, release groups, original dates, credits | On, background, slow |
| Cover Art Archive | None | Not researched | Missing artwork, by MBID | On |
| ListenBrainz | User token for writes | Not researched; honour its rate headers | Scrobbling, similar artists | Off until the user connects |
| Last.fm | API key | Non-commercial; temporary storage only, 100 MB cap; terms text says non-scrobbling use needs a Pro account [S, verify] | Scrobbling only | Off until the user connects |
| AcoustID | Application key | 3 requests per second; free for non-commercial; docs say lookups need a user key from 2027 [S] | Identify untagged local files | Off, opt-in |
| LRCLIB | None | About 45 per minute per IP, about 90 with an identifying User-Agent; honour Retry-After [S] | Lyrics when the server has none | On |

- Rove's intelligence must not depend on Last.fm data, because its terms forbid keeping it.
- At 1 request per second, enriching a 20,000 track library by track would take over 5 hours. Resolve by **release** instead: about 1,500 albums is under an hour, spread over idle time. Many files already carry MBIDs and need no search.
- Shipping a shared Last.fm or AcoustID key inside an open-source client exposes it. Inject keys at build time, let users supply their own, and treat them as public identifiers.

## Sources

Spotify: [December 2026 tiers](https://developer.spotify.com/blog/2026-12-08-updates-to-spotify-for-developers), [access tiers](https://developer.spotify.com/personal/documentation/web-api/concepts/access-tiers), [Soloist](https://developer.spotify.com/personal/documentation/soloist), [February 2026 access update](https://developer.spotify.com/blog/2026-02-06-update-on-developer-access-and-platform-security), [July 2026 changelog](https://developer.spotify.com/documentation/web-api/references/changes/july-2026), [developer policy](https://developer.spotify.com/policy). Apple: [App Review Guidelines](https://developer.apple.com/app-store/review/guidelines/), [Android SDK reports](https://developer.apple.com/forums/thread/838633), [MusicKit](https://developer.apple.com/musickit), [developer tokens](https://developer.apple.com/documentation/applemusicapi/generating-developer-tokens.md). YouTube: [developer policies](https://developers.google.com/youtube/terms/developer-policies). JioSaavn: [API policy](https://www.jiosaavn.com/corporate/api-policy). Deezer: [staff reply on the timeline](https://en.deezercommunity.com/features-feedback-44/deezer-api-shutdown-in-january-2027-why-has-there-been-no-formal-announcement-83774), [community report on closed sign-up](https://en.deezercommunity.com/features-feedback-44/api-auth-impossible-80857). TIDAL: [developer terms](https://developer.tidal.com/documentation/guidelines/guidelines-developer-terms), [design guidelines](https://developer.tidal.com/documentation/guidelines/guidelines-design-guidelines). Jellyfin: [12.0 release](https://jellyfin.org/posts/jellyfin-release-12.0/). Plex: [server API](https://developer.plex.tv/pms/). SoundCloud: [terms](https://developers.soundcloud.com/docs/api/terms-of-use), [rate limits](https://developers.soundcloud.com/docs/api/rate-limits). Amazon Music: [Web API](https://developer.amazon.com/docs/music/API_web_overview_v2.html). Jamendo: [API terms](https://devportal.jamendo.com/api_terms_of_use). OpenSubsonic: [specification](https://github.com/opensubsonic/open-subsonic-api), [Navidrome source](https://github.com/navidrome/navidrome). Metadata: [MusicBrainz rate limiting](https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting), [Last.fm API terms](https://www.last.fm/api/tos), [AcoustID](https://acoustid.org/webservice), [LRCLIB](https://lrclib.net/docs).
