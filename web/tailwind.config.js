/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    extend: {
      colors: {
        brand: {
          50: '#eef6f3',
          100: '#d7eae2',
          200: '#aed5c6',
          600: '#0e6b58',
          700: '#0c5b4c',
          800: '#0a4a3f',
          900: '#07332c',
        },
        paper: '#f7f3ea',
        ink: '#1c2420',
        amber2: '#d98e1b',
        brick: '#b3402a',
      },
      fontFamily: {
        sans: ['"IBM Plex Sans Arabic"', 'system-ui', 'sans-serif'],
      },
      boxShadow: {
        card: '0 1px 2px rgba(28,36,32,.06), 0 4px 16px rgba(28,36,32,.05)',
      },
    },
  },
  plugins: [],
};
