import { defineConfig, mergeConfig } from 'vite';
import app from '../../vite.config.ts';
import { refuseUnmockedApi } from '../unmockedApi.ts';

export default defineConfig(environment => mergeConfig(app(environment), { plugins: [refuseUnmockedApi()] }));
