// Where the reference material lives: the checkouts and jars that scripts/fetch-refs.sh fetches (tlaplus/Examples,
// tlaplus/tlaplus, CommunityModules, tlapm, cursor/plugins, tla-ts, tla2tools.jar, CommunityModules-deps.jar).
// One convention for every script: the directory named by EVERYSTATE_REFS, by default <repository>/refs
// (which .gitignore excludes). The scripts' own flags and environment variables override single paths.
import path from 'node:path';

export const REPO = path.resolve(import.meta.dirname, '..');
export const REFS = path.resolve(process.env.EVERYSTATE_REFS || path.join(REPO, 'refs'));
export const ref = (...parts) => path.join(REFS, ...parts);

export const EXAMPLES = ref('Examples');
export const TLAPLUS = ref('tlaplus');
export const TLC_TEST_MODELS = ref('tlaplus/tlatools/org.lamport.tlatools/test-model');
export const STATECHART_SCRIPTS = ref('cursor-plugins/pstack/skills/statechart/scripts');
export const TLA2TOOLS_JAR = ref('tla2tools.jar');
export const COMMUNITY_DEPS_JAR = ref('CommunityModules-deps.jar');
export const TLA_LIBRARY = ref('tlapm/library') + ':' + ref('CommunityModules/modules');
export const EVERYSTATE_BIN = path.join(REPO, 'target/release/everystate');
