import type { Bundle } from '..'

import admin from './admin.json'
import auth from './auth.json'
import common from './common.json'
import member from './member.json'

/** German: loaded on first use, in its own chunk (see `loaders` in `../index.ts`). */
const de: Bundle = { common, auth, admin, member }

export default de
