FROM python:3.12-slim
WORKDIR /app
RUN pip install --no-cache-dir nicegui numpy
COPY wordfinder/ wordfinder/
COPY game_data/ game_data/
COPY TowersOfBabbleWordFinder.py outfit_font.ttf ./
EXPOSE 8080
CMD ["python", "TowersOfBabbleWordFinder.py", "--server"]
