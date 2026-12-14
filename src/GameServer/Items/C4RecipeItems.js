'use strict';

const fs = require('fs');
const path = require('path');
const FailureLog = require('../../FailureLog');
const NativeAddon = require('../../NativeAddon');

const requireItemsAddon = NativeAddon.createRequiredLoader(['itemsParseRecipesCsv']);
const RECIPE_DATA_PATH = path.join(__dirname, '..', '..', '..', 'data', 'Recipes', 'recipes.csv');

let recipeItems = null;
let recipesById = null;
let recipesByProductId = null;
let recipeSource = null;
let recipeVariantsByProductId = null;
const NO_RECIPES = Object.freeze([]);

function loadRecipeItems() {
    if (recipeItems) return recipeItems;
    recipeItems = {};
    recipesById = {};
    recipesByProductId = {};
    recipeVariantsByProductId = {};
    let rows = [];
    if (fs.existsSync(RECIPE_DATA_PATH)) {
        rows = requireItemsAddon().itemsParseRecipesCsv(fs.readFileSync(RECIPE_DATA_PATH, 'utf8'));
    } else {
        FailureLog.note('recipes.data_missing', new Error(`recipe data not found: ${RECIPE_DATA_PATH}`));
    }
    for (const recipe of rows) {
        if (!recipeItems[recipe.recipeItemId]) recipeItems[recipe.recipeItemId] = recipe;
        if (!recipesById[recipe.recipeId]) {
            recipesById[recipe.recipeId] = recipe;
            (recipeVariantsByProductId[recipe.productId] ||= []).push(recipe);
        }
        if (!recipesByProductId[recipe.productId]) recipesByProductId[recipe.productId] = recipe;
    }
    const sourceRows = Object.freeze(rows);
    recipeSource = Object.freeze({ revision: sourceRows, rows: sourceRows, recipeItems });
    for (const variants of Object.values(recipeVariantsByProductId)) Object.freeze(variants);
    return recipeItems;
}

function resolve(selfId) {
    return loadRecipeItems()[Number(selfId)] || null;
}

function resolveByRecipeId(recipeId) {
    loadRecipeItems();
    return recipesById[Number(recipeId)] || null;
}

function resolveByProductId(productId) {
    loadRecipeItems();
    return recipesByProductId[Number(productId)] || null;
}

function nativeSource() {
    loadRecipeItems();
    return recipeSource;
}

function resolveVariantsByProductId(productId) {
    loadRecipeItems();
    return recipeVariantsByProductId[Number(productId)] || NO_RECIPES;
}

module.exports = {
    RECIPE_DATA_PATH,
    loadRecipeItems,
    resolve,
    resolveByRecipeId,
    resolveByProductId,
    nativeSource,
    loadedSource: () => recipeSource,
    resolveVariantsByProductId
};
